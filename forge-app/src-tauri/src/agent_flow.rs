//! Phase I productized four-agent flow (Conductor / Generator / Expert Reviewer / Grader).
//!
//! Design constraints:
//! - Every role is an independent fresh-context call to the configured OpenAI-compatible
//!   provider, always with model `deepseek-flash` (owner mandate; never pro/v4-pro).
//! - No shared transcript between roles; Reviewer only sees step goal + manifest + rendered
//!   DOM audit/probe + page HTML; Grader only sees step/task/page context + manifest +
//!   the learner's actual payload. Generator never sees Reviewer reasoning, only structured
//!   issues; Reviewer never sees Generator notes/reasoning.
//! - No rule engines / domain-specific checkers. Semantic correctness gate is the
//!   independent Reviewer agent. Deterministic checks here are contract/security/layout only.
//! - Hard caps: tokens, wall clock, revisions, review rounds, repair rounds; cancellation via
//!   CancelToken; safe fallback (simple readable interactive teaching card) rather than blank.
//! - Persistence under `logs/agent/<direction>/` (plans/vN.json + meta, session.json,
//!   candidate.json, pending.json, attempts.jsonl, metrics.jsonl) plus readable md log
//!   round blocks through `state::append_round_with_meta` (old logs/md/export stay compatible).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::cancel::CancelToken;
use crate::coach;
use crate::llm::{self, LlmError, RetryPolicy};
use crate::research::WebResearch;
use crate::state;

pub const AGENT_MODEL: &str = "deepseek-flash";
pub const AGENT_PAGE_SCHEMA: &str = "agent-page-1";
pub const AGENT_PLAN_SCHEMA: &str = "learn-plan-1";
pub const AGENT_SESSION_SCHEMA: &str = "agent-session-1";
pub const AGENT_PENDING_SCHEMA: &str = "agent-pending-1";
pub const AGENT_CANDIDATE_SCHEMA: &str = "agent-candidate-1";

pub const PROMPT_VERSION_PLAN: &str = "agent-conductor-plan-v1";
pub const PROMPT_VERSION_NEGOTIATE: &str = "agent-conductor-negotiate-v1";
pub const PROMPT_VERSION_NEXT: &str = "agent-conductor-next-v1";
pub const PROMPT_VERSION_FEEDBACK: &str = "agent-conductor-feedback-v1";
pub const PROMPT_VERSION_REVIEW_TEXT: &str = "agent-conductor-review-v1";
pub const PROMPT_VERSION_GENERATE: &str = "agent-generator-page-v2";
pub const PROMPT_VERSION_REVISE: &str = "agent-generator-revise-v2";
pub const PROMPT_VERSION_REPAIR: &str = "agent-generator-repair-v2";
pub const PROMPT_VERSION_REVIEWER: &str = "agent-reviewer-v2";
pub const PROMPT_VERSION_GRADER: &str = "agent-grader-v2";

/// Hard orchestration limits (all bounded; unit-tested).
pub const MAX_REVIEW_ROUNDS: u32 = 3; // initial review + up to 2 Generator revisions
pub const MAX_GENERATOR_REVISIONS: u32 = 2;
pub const MAX_VALIDATION_REPAIRS: u32 = 2;
pub const MAX_LAYOUT_REPAIRS: u32 = 2;
pub const MAX_LOCAL_REVISIONS: u32 = 2;
pub const MAX_PLAN_UNITS: usize = 8;
pub const STAGE_TOKEN_CAP: u64 = 180_000;
pub const STAGE_WALL_CAP_SECS: u64 = 240;
pub const ROLE_REQUEST_TIMEOUT_SECS: u64 = 60;
pub const ROLE_WALL_TIMEOUT_SECS: u64 = 90;
pub const MAX_PAGE_BYTES_VALIDATION: usize = 120_000;
pub const MAX_REVIEW_PAGE_CHARS: usize = 24_000;

const VERIFIERS: [&str; 9] = [
    "board", "numeric", "choice", "regions", "match", "order", "text", "code", "rubric",
];
const SIZE_MODES: [&str; 3] = ["compact", "standard", "fullscreen"];

// ---------------------------------------------------------------- transport abstraction

#[derive(Clone, Debug)]
pub struct RoleReply {
    pub content: String,
    pub tokens: u64,
    pub duration_ms: u64,
}

/// Small async transport so orchestration logic is unit-testable without network calls.
pub trait RoleClient: Sync {
    fn call<'a>(
        &'a self,
        prompt: &'a str,
        cancel: &'a CancelToken,
        policy: RetryPolicy,
        temperature: Option<f64>,
    ) -> Pin<Box<dyn Future<Output = Result<RoleReply, LlmError>> + Send + 'a>>;
}

pub struct RealRoleClient {
    pub provider: state::ProviderConfig,
}

impl RoleClient for RealRoleClient {
    fn call<'a>(
        &'a self,
        prompt: &'a str,
        cancel: &'a CancelToken,
        policy: RetryPolicy,
        temperature: Option<f64>,
    ) -> Pin<Box<dyn Future<Output = Result<RoleReply, LlmError>> + Send + 'a>> {
        Box::pin(async move {
            let max_tokens = if prompt.contains("Generator（教学页面生成教师）") {
                Some(8192)
            } else if prompt.contains("独立专家审校者") {
                Some(4096)
            } else if prompt.contains("负责基于真实参考资料/模型知识调研并产出学习计划") {
                // Full plan + research_md for 4-6 units needs more than 2048 output tokens;
                // truncation caused EOF parse failures and safe-fallback plans.
                Some(6144)
            } else {
                Some(2048)
            };
            let (content, tokens, ms) = llm::ask_with_policy_limits(
                prompt,
                AGENT_MODEL,
                &self.provider,
                cancel,
                policy,
                temperature,
                max_tokens,
            )
            .await?;
            Ok(RoleReply {
                content,
                tokens,
                duration_ms: ms,
            })
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct RoleUsage {
    pub role: String,
    pub stage: String,
    pub prompt_version: String,
    pub tokens: u64,
    pub duration_ms: u64,
    pub ok: bool,
    pub error: String,
}

/// Per-command hard budget (tokens + wall clock + cancellation).
#[derive(Clone, Debug)]
pub struct AgentBudget {
    pub max_tokens: u64,
    pub max_wall: Duration,
    pub started: Instant,
    pub tokens: u64,
    pub usages: Vec<RoleUsage>,
}

impl AgentBudget {
    pub fn new(max_tokens: u64, max_wall: Duration) -> Self {
        AgentBudget {
            max_tokens,
            max_wall,
            started: Instant::now(),
            tokens: 0,
            usages: Vec::new(),
        }
    }
    pub fn standard() -> Self {
        Self::new(STAGE_TOKEN_CAP, Duration::from_secs(STAGE_WALL_CAP_SECS))
    }
    pub fn check(&self, cancel: &CancelToken) -> Result<(), String> {
        if cancel.is_cancelled() {
            return Err("已取消".into());
        }
        if self.started.elapsed() > self.max_wall {
            return Err(format!(
                "生成超时（超过 {} 秒上限），请重试",
                self.max_wall.as_secs()
            ));
        }
        if self.tokens >= self.max_tokens {
            return Err(format!(
                "已达到本阶段 token 预算上限（{}），已停止继续调用模型",
                self.max_tokens
            ));
        }
        Ok(())
    }
}

fn role_policy(role: &str) -> RetryPolicy {
    let (retries, total, timeout) = match role {
        "Conductor" => (2, ROLE_WALL_TIMEOUT_SECS, ROLE_REQUEST_TIMEOUT_SECS),
        "Generator" => (2, 110, 75),
        "Reviewer" => (2, ROLE_WALL_TIMEOUT_SECS, ROLE_REQUEST_TIMEOUT_SECS),
        "Grader" => (2, 45, 35),
        _ => (2, ROLE_WALL_TIMEOUT_SECS, ROLE_REQUEST_TIMEOUT_SECS),
    };
    RetryPolicy {
        max_retries: retries,
        base_delay: Duration::from_millis(300),
        max_total: Duration::from_secs(total),
        request_timeout: Duration::from_secs(timeout),
    }
}

fn role_temperature(role: &str) -> Option<f64> {
    match role {
        "Conductor" | "Reviewer" | "Grader" => Some(0.0),
        "Generator" => Some(0.35),
        _ => None,
    }
}

async fn call_role(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    role: &str,
    stage: &str,
    prompt_version: &str,
    prompt: &str,
    cancel: &CancelToken,
) -> Result<RoleReply, String> {
    budget.check(cancel)?;
    let started = Instant::now();
    let res = client
        .call(
            prompt,
            cancel,
            role_policy(role),
            role_temperature(role),
        )
        .await;
    let measured = started.elapsed().as_millis() as u64;
    match res {
        Ok(r) => {
            let tokens = r.tokens;
            let dur = if r.duration_ms > 0 {
                r.duration_ms
            } else {
                measured
            };
            budget.tokens = budget.tokens.saturating_add(tokens);
            let ev = state::TraceEvent::new(&format!("agent:{}:{}", role, stage), "ok", tokens, "")
                .duration(dur)
                .model(AGENT_MODEL)
                .prompt(prompt_version)
                .note(&format!("role={} stage={}", role, stage));
            state::trace_event(ev);
            if tokens > 0 {
                state::add_usage(tokens);
            }
            budget.usages.push(RoleUsage {
                role: role.to_string(),
                stage: stage.to_string(),
                prompt_version: prompt_version.to_string(),
                tokens,
                duration_ms: dur,
                ok: true,
                error: String::new(),
            });
            Ok(RoleReply {
                content: r.content,
                tokens,
                duration_ms: dur,
            })
        }
        Err(e) => {
            let cancelled = e.is_cancelled() || cancel.is_cancelled();
            let result = if cancelled {
                "cancelled"
            } else if e.kind == "timeout" {
                "timeout"
            } else {
                "error"
            };
            let err_text = if cancelled {
                "已取消".to_string()
            } else {
                e.summary()
            };
            let ev = state::TraceEvent::new(&format!("agent:{}:{}", role, stage), result, 0, &err_text)
                .duration(measured)
                .model(AGENT_MODEL)
                .prompt(prompt_version)
                .note(&format!("role={} stage={}", role, stage));
            state::trace_event(ev);
            budget.usages.push(RoleUsage {
                role: role.to_string(),
                stage: stage.to_string(),
                prompt_version: prompt_version.to_string(),
                tokens: 0,
                duration_ms: measured,
                ok: false,
                error: err_text.clone(),
            });
            if cancelled {
                Err("已取消".into())
            } else {
                Err(err_text)
            }
        }
    }
}

// ---------------------------------------------------------------- data model

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct SourceCitation {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub used_for: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PlanUnit {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    #[serde(default)]
    pub teaching_approach: String,
    #[serde(default)]
    pub materials: Vec<String>,
    #[serde(default)]
    pub estimated_minutes: u32,
    #[serde(default)]
    pub sources: Vec<SourceCitation>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PlanStage {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub units: Vec<PlanUnit>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PlanResearch {
    #[serde(default)]
    pub network_used: bool,
    #[serde(default)]
    pub fallback_to_model_knowledge: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub sources_used: Vec<SourceCitation>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct NegotiationEntry {
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub kept: Vec<String>,
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub confirmation_note: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct LearnPlan {
    #[serde(default)]
    pub schema_version: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub domain_label: String,
    #[serde(default)]
    pub learner_profile: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub research: PlanResearch,
    #[serde(default)]
    pub stages: Vec<PlanStage>,
    #[serde(default)]
    pub sources: Vec<SourceCitation>,
    #[serde(default)]
    pub negotiation_history: Vec<NegotiationEntry>,
    #[serde(default)]
    pub version: u32,
}

impl LearnPlan {
    pub fn units_flat(&self) -> Vec<(usize, &PlanUnit)> {
        let mut out = Vec::new();
        let mut i = 0usize;
        for st in &self.stages {
            for u in &st.units {
                out.push((i, u));
                i += 1;
            }
        }
        out
    }
    pub fn unit_by_id(&self, id: &str) -> Option<&PlanUnit> {
        self.stages
            .iter()
            .flat_map(|s| s.units.iter())
            .find(|u| u.id == id)
    }
    pub fn unit_index(&self, id: &str) -> Option<usize> {
        self.units_flat().into_iter().find(|(_, u)| u.id == id).map(|(i, _)| i)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct UnitChange {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PlanDiff {
    #[serde(default)]
    pub kept_unit_ids: Vec<String>,
    #[serde(default)]
    pub modified_units: Vec<UnitChange>,
    #[serde(default)]
    pub removed_unit_ids: Vec<String>,
    #[serde(default)]
    pub added_units: Vec<UnitChange>,
    #[serde(default)]
    pub reordered: bool,
    #[serde(default)]
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PlanVersionMeta {
    #[serde(default)]
    pub schema_version: String,
    pub version: u32,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub negotiation_md: String,
    #[serde(default)]
    pub reply: String,
    #[serde(default)]
    pub research_md: String,
    #[serde(default)]
    pub diff: Option<PlanDiff>,
    #[serde(default)]
    pub degraded: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct ValidationReport {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub bytes: usize,
    #[serde(default)]
    pub token_uses: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct ReviewerIssue {
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub suggestion: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct ReviewerVerdict {
    #[serde(default)]
    pub pass: bool,
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub issues: Vec<ReviewerIssue>,
    #[serde(default)]
    pub checked: Value,
}

impl ReviewerVerdict {
    pub fn blocking_issues(&self) -> Vec<&ReviewerIssue> {
        self.issues
            .iter()
            .filter(|i| {
                let s = i.severity.trim().to_ascii_lowercase();
                matches!(s.as_str(), "critical" | "major")
            })
            .collect()
    }
    /// Defensive gate: pass=true but with any critical/major issue is still a fail.
    pub fn gate_pass(&self) -> bool {
        self.pass && self.blocking_issues().is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct GraderVerdict {
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub correct: bool,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub error_attribution: String,
    #[serde(default)]
    pub error_attribution_zh: String,
    #[serde(default)]
    pub next_step: String,
    #[serde(default)]
    pub reasoning_summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct RenderCheckReport {
    pub ok: bool,
    #[serde(default)]
    pub hard: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub first_screen: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct AgentCandidate {
    #[serde(default)]
    pub schema_version: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub plan_version: u32,
    #[serde(default)]
    pub unit_id: String,
    #[serde(default)]
    pub step_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub manifest: Value,
    #[serde(default)]
    pub page_html: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub validation: ValidationReport,
    #[serde(default)]
    pub generator_attempts: u32,
    #[serde(default)]
    pub validation_repairs: u32,
    /// Number of Reviewer review rounds already consumed for this step candidate.
    #[serde(default)]
    pub review_round: u32,
    #[serde(default)]
    pub total_revisions: u32,
    #[serde(default)]
    pub layout_repairs: u32,
    #[serde(default)]
    pub local_revision: bool,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub fallback_reason: String,
    #[serde(default)]
    pub adaptation: Option<Value>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct AgentAttempt {
    #[serde(default)]
    pub attempt_id: String,
    #[serde(default)]
    pub ts: String,
    #[serde(default)]
    pub step_id: String,
    #[serde(default)]
    pub unit_id: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub correct: bool,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub error_attribution: String,
    #[serde(default)]
    pub error_attribution_zh: String,
    #[serde(default)]
    pub next_step: String,
    #[serde(default)]
    pub hints_used: u32,
    #[serde(default)]
    pub attempt_index: u32,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub rendered_in_page: bool,
    #[serde(default)]
    pub feedback_render_mode: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct PageFeedbackEvent {
    #[serde(default)]
    pub ts: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub intent: String,
    #[serde(default)]
    pub guidance: String,
    #[serde(default)]
    pub revised: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct RevisionRecord {
    #[serde(default)]
    pub ts: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub from_step: String,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct LearnerState {
    #[serde(default)]
    pub hints_used: u32,
    #[serde(default)]
    pub hints_total: u32,
    #[serde(default)]
    pub attempts: Vec<AgentAttempt>,
    #[serde(default)]
    pub wrong_payloads: Vec<Value>,
    #[serde(default)]
    pub feedback_events: Vec<PageFeedbackEvent>,
    #[serde(default)]
    pub revision_history: Vec<RevisionRecord>,
    #[serde(default)]
    pub last_error_attribution: String,
    #[serde(default)]
    pub last_error_attribution_zh: String,
    #[serde(default)]
    pub last_feedback: String,
    #[serde(default)]
    pub next_focus: String,
    #[serde(default)]
    pub passed_units: Vec<String>,
    #[serde(default)]
    pub skipped_units: Vec<String>,
    #[serde(default)]
    pub last_step_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct AgentSession {
    #[serde(default)]
    pub schema_version: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub goal: String,
    /// planning / negotiating / confirmed / learning
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub plan_version: Option<u32>,
    #[serde(default)]
    pub confirmed_version: Option<u32>,
    #[serde(default)]
    pub plan_versions: Vec<u32>,
    #[serde(default)]
    pub current_unit_id: String,
    #[serde(default)]
    pub current_step_id: String,
    #[serde(default)]
    pub step_seq: u32,
    #[serde(default)]
    pub current_unit_index: Option<usize>,
    #[serde(default)]
    pub learner: LearnerState,
    #[serde(default)]
    pub local_revision_count: u32,
    #[serde(default)]
    pub layout_repair_count: u32,
    #[serde(default)]
    pub fallback_count: u32,
    #[serde(default)]
    pub role_usage: Vec<RoleUsage>,
    #[serde(default)]
    pub last_review_summary: String,
    #[serde(default)]
    pub confirmed_at: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct AgentPending {
    #[serde(default)]
    pub schema_version: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub plan_version: u32,
    #[serde(default)]
    pub unit_id: String,
    #[serde(default)]
    pub unit_index: Option<usize>,
    #[serde(default)]
    pub step_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub manifest: Value,
    #[serde(default)]
    pub page_html: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub page_context: Value,
    #[serde(default)]
    pub layout_warnings: Vec<String>,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub fallback_reason: String,
    #[serde(default)]
    pub hints_used: u32,
    #[serde(default)]
    pub hints_revealed: u32,
    #[serde(default)]
    pub revision_count: u32,
    #[serde(default)]
    pub local_revision_count: u32,
    #[serde(default)]
    pub layout_repair_count: u32,
    #[serde(default)]
    pub attempts_count: u32,
    #[serde(default)]
    pub last_feedback: Option<Value>,
    #[serde(default)]
    pub last_review: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

// ---------------------------------------------------------------- views

#[derive(Clone, Debug, Serialize)]
pub struct AgentStateView {
    pub exists: bool,
    /// none / plan / needs_audit / step / confirmed / done
    pub kind: String,
    pub direction: String,
    pub goal: String,
    pub phase: String,
    pub payload: Value,
}

impl AgentStateView {
    pub fn none(direction: &str, goal: &str) -> Self {
        AgentStateView {
            exists: false,
            kind: "none".into(),
            direction: direction.to_string(),
            goal: goal.to_string(),
            phase: String::new(),
            payload: json!({}),
        }
    }
}

// ---------------------------------------------------------------- storage helpers

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn agent_root(direction: &str) -> Result<std::path::PathBuf, String> {
    let safe = state::agent_safe_name(direction);
    if safe.is_empty() {
        return Err("还没有方向".into());
    }
    state::agent_dir(&safe).ok_or_else(|| "方向名无效".into())
}

fn read_json_file<T: for<'d> Deserialize<'d>>(path: &std::path::Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_file<T: Serialize>(path: &std::path::Path, value: &T) -> Result<(), String> {
    let body = serde_json::to_string_pretty(value).map_err(|e| format!("序列化失败：{}", e))?;
    state::atomic_write(path, body.as_bytes()).map_err(|e| format!("写入失败：{}", e))
}

pub fn session_path(direction: &str) -> Option<std::path::PathBuf> {
    agent_root(direction).ok().map(|d| d.join("session.json"))
}
pub fn candidate_path(direction: &str) -> Option<std::path::PathBuf> {
    agent_root(direction).ok().map(|d| d.join("candidate.json"))
}
pub fn pending_path(direction: &str) -> Option<std::path::PathBuf> {
    agent_root(direction).ok().map(|d| d.join("pending.json"))
}
pub fn attempts_path(direction: &str) -> Option<std::path::PathBuf> {
    agent_root(direction).ok().map(|d| d.join("attempts.jsonl"))
}
pub fn plan_path(direction: &str, version: u32) -> Option<std::path::PathBuf> {
    agent_root(direction)
        .ok()
        .map(|d| d.join("plans").join(format!("v{}.json", version)))
}
pub fn plan_meta_path(direction: &str, version: u32) -> Option<std::path::PathBuf> {
    agent_root(direction)
        .ok()
        .map(|d| d.join("plans").join(format!("v{}.meta.json", version)))
}

pub fn load_session(direction: &str) -> Option<AgentSession> {
    read_json_file::<AgentSession>(&session_path(direction)?)
}
pub fn save_session(sess: &AgentSession) -> Result<(), String> {
    let path = session_path(&sess.direction).ok_or_else(|| "方向名无效".to_string())?;
    let mut out = sess.clone();
    out.updated_at = now();
    write_json_file(&path, &out)
}
pub fn load_candidate(direction: &str) -> Option<AgentCandidate> {
    read_json_file::<AgentCandidate>(&candidate_path(direction)?)
}
pub fn save_candidate(c: &AgentCandidate) -> Result<(), String> {
    let path = candidate_path(&c.direction).ok_or_else(|| "方向名无效".to_string())?;
    write_json_file(&path, c)
}
pub fn clear_candidate(direction: &str) {
    if let Some(p) = candidate_path(direction) {
        let _ = std::fs::remove_file(p);
    }
}
pub fn load_pending(direction: &str) -> Option<AgentPending> {
    read_json_file::<AgentPending>(&pending_path(direction)?)
}
pub fn save_pending(p: &AgentPending) -> Result<(), String> {
    let path = pending_path(&p.direction).ok_or_else(|| "方向名无效".to_string())?;
    let mut out = p.clone();
    out.updated_at = now();
    write_json_file(&path, &out)
}
pub fn clear_pending(direction: &str) {
    if let Some(p) = pending_path(direction) {
        for extra in [p.clone(), {
            let mut b = p.as_os_str().to_os_string();
            b.push(".bak");
            std::path::PathBuf::from(b)
        }] {
            let _ = std::fs::remove_file(extra);
        }
    }
}
pub fn load_plan_version(direction: &str, version: u32) -> Option<LearnPlan> {
    let mut p = read_json_file::<LearnPlan>(&plan_path(direction, version)?)?;
    p.version = version;
    Some(p)
}
pub fn load_plan_meta(direction: &str, version: u32) -> PlanVersionMeta {
    let path = plan_meta_path(direction, version);
    path.and_then(|p| read_json_file::<PlanVersionMeta>(&p))
        .unwrap_or(PlanVersionMeta {
            schema_version: AGENT_PLAN_SCHEMA.into(),
            version,
            ..Default::default()
        })
}
pub fn save_plan_version(direction: &str, plan: &LearnPlan, meta: &PlanVersionMeta) -> Result<(), String> {
    let path = plan_path(direction, meta.version).ok_or_else(|| "方向名无效".to_string())?;
    let meta_path = plan_meta_path(direction, meta.version).ok_or_else(|| "方向名无效".to_string())?;
    let mut p = plan.clone();
    p.version = meta.version;
    write_json_file(&path, &p)?;
    write_json_file(&meta_path, meta)?;
    Ok(())
}
pub fn clear_agent_files(direction: &str) {
    state::clear_agent(direction);
}

fn append_attempt_line(direction: &str, attempt: &AgentAttempt) {
    if let Some(path) = attempts_path(direction) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(line) = serde_json::to_string(attempt) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let _ = writeln!(f, "{}", line);
            }
        }
    }
}

fn append_metrics_line(direction: &str, usages: &[RoleUsage]) {
    if usages.is_empty() {
        return;
    }
    if let Ok(dir) = agent_root(direction) {
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("metrics.jsonl");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            for u in usages {
                if let Ok(line) = serde_json::to_string(u) {
                    let _ = writeln!(f, "{}", line);
                }
            }
        }
    }
}

fn merge_usage(sess: &mut AgentSession, usages: &[RoleUsage]) {
    sess.role_usage.extend(usages.iter().cloned());
    // Bound in-session history (metrics.jsonl keeps the full per-call ledger).
    if sess.role_usage.len() > 400 {
        let start = sess.role_usage.len() - 400;
        sess.role_usage = sess.role_usage[start..].to_vec();
    }
    append_metrics_line(&sess.direction, usages);
}

fn record_budget(sess: &mut AgentSession, budget: &AgentBudget) {
    merge_usage(sess, &budget.usages);
}

/// Public helper for command layer: merge a budgeted role-call ledger into the session.
pub fn apply_budget(sess: &mut AgentSession, budget: &AgentBudget) {
    record_budget(sess, budget);
}

// ---------------------------------------------------------------- text / JSON parsing helpers

fn strip_fences(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```JSON")).unwrap_or(t);
    let t = t.strip_prefix("```").unwrap_or(t);
    let t = t.strip_suffix("```").unwrap_or(t);
    t.trim().to_string()
}

fn extract_json_object(text: &str) -> Result<Value, String> {
    let cleaned = strip_fences(text);
    if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
        if v.is_object() {
            return Ok(v);
        }
    }
    let start = cleaned.find('{').ok_or_else(|| "模型返回没有 JSON 对象".to_string())?;
    let end = cleaned.rfind('}').ok_or_else(|| "模型返回 JSON 不完整".to_string())?;
    if end <= start {
        return Err("模型返回 JSON 不完整".into());
    }
    serde_json::from_str::<Value>(&cleaned[start..=end])
        .map_err(|e| format!("模型返回 JSON 解析失败：{}", e))
}

fn as_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn as_string_vec(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|x| match x {
                Value::String(s) => s.trim().to_string(),
                other => other.to_string(),
            })
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                Vec::new()
            } else {
                vec![s.trim().to_string()]
            }
        }
        _ => Vec::new(),
    }
}

fn parse_sources(v: Option<&Value>) -> Vec<SourceCitation> {
    let mut out = Vec::new();
    if let Some(Value::Array(arr)) = v {
        for item in arr {
            match item {
                Value::String(s) => {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(SourceCitation {
                            title: t.to_string(),
                            url: String::new(),
                            used_for: String::new(),
                        });
                    }
                }
                Value::Object(o) => {
                    let title = as_string(o.get("title"));
                    let url = as_string(o.get("url"));
                    let used_for = as_string(o.get("used_for"));
                    if !title.is_empty() || !url.is_empty() {
                        out.push(SourceCitation {
                            title: if title.is_empty() { url.clone() } else { title },
                            url,
                            used_for,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn cap_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// ---------------------------------------------------------------- plans

fn normalize_plan_value(v: &Value, fallback_goal: &str) -> Result<LearnPlan, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| "计划不是 JSON 对象".to_string())?;
    let mut plan = LearnPlan {
        schema_version: AGENT_PLAN_SCHEMA.into(),
        domain: as_string(obj.get("domain")),
        domain_label: as_string(obj.get("domain_label")),
        learner_profile: as_string(obj.get("learner_profile")),
        goal: {
            let g = as_string(obj.get("goal"));
            if g.is_empty() { fallback_goal.trim().to_string() } else { g }
        },
        research: PlanResearch::default(),
        stages: Vec::new(),
        sources: parse_sources(obj.get("sources")),
        negotiation_history: Vec::new(),
        version: 0,
    };
    if let Some(r) = obj.get("research").and_then(|x| x.as_object()) {
        plan.research = PlanResearch {
            network_used: r.get("network_used").and_then(|x| x.as_bool()).unwrap_or(false),
            fallback_to_model_knowledge: r
                .get("fallback_to_model_knowledge")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            summary: as_string(r.get("summary")),
            sources_used: parse_sources(r.get("sources_used")),
        };
    }
    if let Some(nh) = obj.get("negotiation_history").and_then(|x| x.as_array()) {
        for n in nh {
            if let Some(o) = n.as_object() {
                plan.negotiation_history.push(NegotiationEntry {
                    round: o.get("round").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                    feedback: as_string(o.get("feedback")),
                    confirmed: o.get("confirmed").and_then(|x| x.as_bool()).unwrap_or(false),
                    kept: as_string_vec(o.get("kept")),
                    changed: as_string_vec(o.get("changed")),
                    confirmation_note: as_string(o.get("confirmation_note")),
                    created_at: as_string(o.get("created_at")),
                });
            }
        }
    }
    let mut raw_stages: Vec<Value> = Vec::new();
    if let Some(Value::Array(arr)) = obj.get("stages") {
        raw_stages = arr.clone();
    } else if let Some(Value::Array(arr)) = obj.get("units") {
        raw_stages.push(json!({"id":"s1","title":"学习阶段","goal":plan.goal,"units":arr}));
    }
    let mut unit_seq = 0usize;
    let mut seen_ids: HashSet<String> = HashSet::new();
    for (si, stv) in raw_stages.iter().enumerate() {
        let so = match stv.as_object() {
            Some(o) => o,
            None => continue,
        };
        let mut stage = PlanStage {
            id: {
                let id = as_string(so.get("id"));
                if id.is_empty() { format!("s{}", si + 1) } else { id }
            },
            title: as_string(so.get("title")),
            goal: as_string(so.get("goal")),
            units: Vec::new(),
        };
        if let Some(Value::Array(units)) = so.get("units") {
            for uv in units {
                unit_seq += 1;
                if unit_seq > MAX_PLAN_UNITS {
                    break;
                }
                let uo = match uv.as_object() {
                    Some(o) => o,
                    None => continue,
                };
                let mut id = as_string(uo.get("id"));
                if id.is_empty() {
                    id = format!("u{}", unit_seq);
                }
                while seen_ids.contains(&id) {
                    id = format!("{}-{}", id, unit_seq);
                }
                seen_ids.insert(id.clone());
                let title = {
                    let t = as_string(uo.get("title"));
                    if t.is_empty() { format!("第 {} 单元", unit_seq) } else { t }
                };
                let what = as_string(uo.get("what"));
                let mut acceptance = as_string_vec(uo.get("acceptance_criteria"));
                if acceptance.is_empty() {
                    acceptance = as_string_vec(uo.get("acceptance"));
                }
                let mut prereq = as_string_vec(uo.get("prerequisites"));
                if prereq.is_empty() {
                    prereq = as_string_vec(uo.get("prereq"));
                }
                let minutes = uo
                    .get("estimated_minutes")
                    .and_then(|x| x.as_u64())
                    .or_else(|| uo.get("minutes").and_then(|x| x.as_u64()))
                    .unwrap_or(8) as u32;
                stage.units.push(PlanUnit {
                    id,
                    title,
                    what,
                    why: as_string(uo.get("why")),
                    prerequisites: prereq,
                    acceptance_criteria: acceptance,
                    teaching_approach: as_string(uo.get("teaching_approach")),
                    materials: as_string_vec(uo.get("materials")),
                    estimated_minutes: minutes.max(1),
                    sources: parse_sources(uo.get("sources")),
                });
            }
        }
        if !stage.units.is_empty() {
            plan.stages.push(stage);
        }
    }
    if plan.units_flat().is_empty() {
        return Err("计划没有任何可教可练的单元".into());
    }
    if plan.domain.is_empty() {
        plan.domain = "general".into();
    }
    if plan.domain_label.is_empty() {
        plan.domain_label = plan.domain.clone();
    }
    if plan.goal.trim().is_empty() {
        plan.goal = fallback_goal.trim().to_string();
    }
    plan.stages.truncate(4);
    Ok(plan)
}

pub fn parse_plan_output(text: &str, fallback_goal: &str) -> Result<(LearnPlan, String, String), String> {
    let v = extract_json_object(text)?;
    let obj = v.as_object().ok_or_else(|| "计划输出不是对象".to_string())?;
    let plan_val = obj.get("plan").unwrap_or(&v);
    let plan = normalize_plan_value(plan_val, fallback_goal)?;
    let research_md = as_string(obj.get("research_md"));
    let negotiation_md = as_string(obj.get("negotiation_md"));
    Ok((plan, research_md, negotiation_md))
}

pub fn parse_negotiation_output(
    text: &str,
    fallback_goal: &str,
    old_plan: &LearnPlan,
    feedback: &str,
) -> Result<(LearnPlan, String, String, Option<PlanDiff>), String> {
    let v = extract_json_object(text)?;
    let obj = v.as_object().ok_or_else(|| "协商输出不是对象".to_string())?;
    let plan_val = obj.get("plan").unwrap_or(&v);
    let mut new_plan = normalize_plan_value(plan_val, fallback_goal)?;
    if new_plan.goal.trim().is_empty() {
        new_plan.goal = old_plan.goal.clone();
    }
    let reply = as_string(obj.get("negotiation_md"));
    let reply = if reply.is_empty() {
        as_string(obj.get("reply"))
    } else {
        reply
    };
    let diff = plan_diff(old_plan, &new_plan);
    if let Some(entry) = new_plan.negotiation_history.last_mut() {
        if entry.feedback.is_empty() {
            entry.feedback = feedback.to_string();
        }
    }
    Ok((new_plan, reply.clone(), reply, Some(diff)))
}

fn unit_changed(a: &PlanUnit, b: &PlanUnit) -> bool {
    a.title != b.title
        || a.what != b.what
        || a.why != b.why
        || a.prerequisites != b.prerequisites
        || a.acceptance_criteria != b.acceptance_criteria
        || a.teaching_approach != b.teaching_approach
        || a.materials != b.materials
        || a.estimated_minutes != b.estimated_minutes
        || a.sources != b.sources
}

/// Incremental plan diff: kept / modified / removed / added / reordered.
pub fn plan_diff(old: &LearnPlan, new: &LearnPlan) -> PlanDiff {
    let old_units: Vec<&PlanUnit> = old.units_flat().into_iter().map(|(_, u)| u).collect();
    let new_units: Vec<&PlanUnit> = new.units_flat().into_iter().map(|(_, u)| u).collect();
    let old_map: HashMap<&str, &PlanUnit> = old_units.iter().map(|u| (u.id.as_str(), *u)).collect();
    let new_map: HashMap<&str, &PlanUnit> = new_units.iter().map(|u| (u.id.as_str(), *u)).collect();
    let mut diff = PlanDiff::default();
    for ou in &old_units {
        if let Some(nu) = new_map.get(ou.id.as_str()) {
            if unit_changed(ou, nu) {
                diff.modified_units.push(UnitChange {
                    id: ou.id.clone(),
                    title: nu.title.clone(),
                    reason: {
                        let mut reasons = Vec::new();
                        if ou.title != nu.title {
                            reasons.push("标题".to_string());
                        }
                        if ou.what != nu.what {
                            reasons.push("内容".to_string());
                        }
                        if ou.acceptance_criteria != nu.acceptance_criteria {
                            reasons.push("验收标准".to_string());
                        }
                        if ou.prerequisites != nu.prerequisites {
                            reasons.push("前置条件".to_string());
                        }
                        if ou.teaching_approach != nu.teaching_approach {
                            reasons.push("教学法".to_string());
                        }
                        if reasons.is_empty() {
                            "细节".to_string()
                        } else {
                            reasons.join("/")
                        }
                    },
                });
            } else {
                diff.kept_unit_ids.push(ou.id.clone());
            }
        } else {
            diff.removed_unit_ids.push(ou.id.clone());
        }
    }
    for nu in &new_units {
        if !old_map.contains_key(nu.id.as_str()) {
            diff.added_units.push(UnitChange {
                id: nu.id.clone(),
                title: nu.title.clone(),
                reason: "新增单元".into(),
            });
        }
    }
    let old_pos: Vec<&str> = old_units
        .iter()
        .map(|u| u.id.as_str())
        .filter(|id| new_map.contains_key(id))
        .collect();
    let new_pos: Vec<&str> = new_units
        .iter()
        .map(|u| u.id.as_str())
        .filter(|id| old_map.contains_key(id))
        .collect();
    diff.reordered = old_pos != new_pos;
    let mut summary = format!(
        "保留 {} 个，修改 {} 个，删除 {} 个，新增 {} 个",
        diff.kept_unit_ids.len(),
        diff.modified_units.len(),
        diff.removed_unit_ids.len(),
        diff.added_units.len()
    );
    if diff.reordered {
        summary.push_str("，顺序有调整");
    }
    diff.summary = summary;
    diff
}

fn plan_confirm_mark(plan: &mut LearnPlan, version: u32) {
    let ts = now();
    for e in plan.negotiation_history.iter_mut() {
        if e.round == version {
            e.confirmed = true;
            if e.created_at.is_empty() {
                e.created_at = ts.clone();
            }
        }
    }
}

// ---------------------------------------------------------------- prompts

fn contract_rules() -> &'static str {
    r##"## Thin contract (agent-page-1) — HARD requirements
- Output ONE self-contained HTML document with inline CSS/JS/SVG only. NO external URLs (http:// or https://, except SVG xmlns if needed), no external scripts/fonts/images, no fetch/XMLHttpRequest/WebSocket/sendBeacon, no localStorage/sessionStorage/cookie/indexedDB, no Tauri APIs, no parent/top DOM access or navigation. Use window.sparky bridge only.
- Host injects design tokens (:root --sp-*), base CSS, window.sparky bridge and probe before your scripts. Sandboxed iframe sandbox="allow-scripts" + CSP default-src 'none'; connect-src 'none'.
- Use host tokens (var(--sp-*), at least 3 uses). v3 visual contract: the lesson page renders on a warm-paper workbench (bridge defaults html[data-sp-surface="paper"], use --sp-paper* / --sp-text / --sp-surface / --sp-pass-ink / --sp-warn-ink), with calm cards, thin borders and a clear primary exercise. ALL visible text including SVG <text> >= 12px (body >= 14px), contrast >= 4.5:1, outer padding >= 24px (>=16px at narrow), no edge hugging, no horizontal overflow at 1280x800 and 900x700, hit targets >= 32px, responsive @media (max-width:760px).
- FIRST-SCREEN HARD RULE: the iframe viewport is about 1080x450 at 1280x800 and ~840x390 at 900x700. Put the main exercise container id="exercise" (or data-sp-exercise), main diagram/demo, task text, answer controls, submit button id="submit-btn" and feedback area id="page-feedback" ALL visible inside the FIRST viewport at BOTH 840x390 and 1080x450 WITHOUT scrolling. No tall intro/knowledge cards before the exercise; keep header compact (<= ~80px). Vertical scroll is allowed only for secondary material. Aim <= 18KB page HTML (max 64KB).
- Bridge API: call window.sparky.ready({step:"..."}) once when interactive (REQUIRED). Call window.sparky.submit(payload) on EVERY submission (REQUIRED), including resubmission after a wrong answer. NEVER lock the exercise after submitting: no submitted/answered guard, do not disable inputs/buttons after submit, do not freeze the selection. Wrong then correct must produce different payloads and stay editable/resubmittable.
- Single task (legacy): manifest verifier {type,spec} + answer_key; page submits {type:"<verifier type>", value:<verifier payload>}.
- DEFAULT SINGLE EXERCISE: strongly prefer ONE clear single-answer exercise (legacy verifier + answer_key). Only use manifest `"tasks"` multi-question when the step explicitly needs 2 independent short answers and each has its own unambiguous prompt/input (max 2 tasks); NEVER share one ambiguous diagram/marker between tasks, NEVER make multi-select board tasks ("click all liberties/气"), and NEVER put multiple white groups/shared symbols that make "this group" ambiguous. If a step goal lists several skills, pick the single clearest exercise that satisfies the acceptance criteria instead of cramming everything into one page. When multi-task is used: `"tasks":[{"id":"t1","prompt":"...","verifier":{"type":"...","spec":{...}},"answer_key":{...}}, ...]` (2 tasks); page collects ALL sub-question answers and submits {type:"multi", value:{answers:[{id:"t1",type:"...",value:...},{id:"t2",type:"...",value:...}]}}. Every sub-task answer must be included; each task verifier/answer_key must agree; do NOT omit numeric/text sub-answers.
- Manifest MUST include `domain`, `unit_id`, `step_id` EXACTLY as given by the orchestrator (do not invent a different step_id), `title`, `task` (student-visible, specific, no answer leak), `size_mode` ("compact"|"standard"|"fullscreen"), `verifier`/`tasks`, `answer_key`, `hints` (1-3 progressive non-answer-leaking strings), `sources` (array; may be empty), `teaching_approach` (1-3 Chinese sentences), optional `adaptation`.
- Verifier types: board {points:[{x,y,side}],default_side?} <= payload {points:[{x,y,side}]}; numeric {expected,tolerance?,unit?} <= payload {value:number}; choice {expected:[..]} <= payload {choice}/{choices}; text {accept_any?/keywords?} <= payload {text}; order {order} <= payload {order}; regions/match; rubric {rubric,reference_answer} <= payload {text}. answer_key MUST agree exactly with verifier.spec.
- In-page Grader feedback (REQUIRED): keep a visible dedicated container id="page-feedback" (above-the-fold, in the main flow below the task — not a side input column or modal). Subscribe with window.sparky.onHostMessage(fn). On message type "feedback", payload contains {attempt_id, attempt_index?, verdict:"pass"|"retry"|"partial", correct, feedback, error_attribution, error_attribution_zh, next_step, score}. The host bridge already renders a standard warm-paper feedback card via window.sparky.renderFeedback(payload) into #page-feedback; you may call renderFeedback(payload) yourself or render your own card with the same pass/retry icon+text+color semantics. Always show concrete Chinese feedback, localized attribution label (归因：payload.error_attribution_zh, never only raw English enum), and next_step when present. After rendering call window.sparky.event("feedback_rendered", {attempt_id: payload.attempt_id, rendered: true}). Wrong feedback must NOT lock the exercise: keep it editable and resubmittable.
- Unified in-page learner feedback channel (REQUIRED): ONE compact inline/dock area with input id="learner-feedback-input", send button id="learner-feedback-send", AND quick chips with data-sp-feedback-chip (must include "没听懂", "换个例子", "太简单"; optional "换个图", "讲慢一点", "其他"). On chip click or send, emit window.sparky.event("learner_feedback", {text:<text>}) and show small in-page confirmation "已发送，老师会据此调整本页". No second side panel or host chat column.
- Optional host messages: "hint" (show small in-page hint note), "theme" (bridge auto-sets data-sp-theme), "reset" (clear answer/feedback/confirmation).
- NO answer leakage before submission: never display answer_key or mark/highlight/ring/arrow/color-dot the correct answer/option/point before submission. Hints scaffold without stating the answer.
- Domain correctness is #1: independently recompute every fact, rule, diagram connection, calculation, coordinate, unit, and the answer key before writing. An independent expert Reviewer will reject semantically wrong pages. Keep ONE main exercise + at most one compact main diagram; no extra bonus mini-diagrams unless required.
- PAGE-SIZED EXERCISE: acceptance_criteria in the plan is a UNIT-level goal; this single page only needs ONE clearest representative exercise aligned with the step goal (do not cram 5 exercises or try to cover every bullet in one page). The page's submit payload structure MUST exactly match manifest verifier/tasks (single: {type, value:{...}}; multi: {type:"multi", value:{answers:[{id,type,value}, ...]}}) — double-check this before output.
- SIMPLICITY / UNAMBIGUITY (HARD): if a board task, use ONE clearly described group/position and ONE empty single-point target (never multiple white groups, never shared △ markers, never ask to click multiple points; <= 7 stones in a clear local position). Rule-heavy concepts (禁着/劫/死活/自杀/规则例外) must be ONE simple single-answer choice or single-point board question with ONE unambiguous diagram — never combine multiple rules, multiple diagrams, or multiple sub-questions in one page. If a circuit task, draw ONE clear diagram with explicit labels and unambiguous topology: use simple orthogonal wires, add junction dots at every real electrical node, never label a non-junction crossing as a node, avoid crossing wires and dangling components, and prefer a single choice/numeric equivalent-resistance question when the diagram would need more than ~4 components. Keep page compact (prefer <= 12KB) with minimal header so #exercise and #submit-btn fit in the first viewport.
"##
}

fn generator_contract_prompt() -> String {
    format!(
        "你是 Sparky Learn Anything 的 Generator（教学页面生成教师），与独立专家 Reviewer / Grader 完全隔离。\n职责：根据步骤目标与学习者上下文生成一个自包含、可交互、中文教学页面 page.html + 薄 manifest.json + notes.md。\n{}\n## Output format (STRICT)\n只输出三段，不要 markdown 围栏或额外解释：\n===MANIFEST===\n{{ ...合法 JSON 对象... }}\n===PAGE_HTML===\n<!doctype html>\n<html lang=\"zh-CN\">...</html>\n===NOTES===\n简短中文：教学方法、交互、你自行核对的事实/计算/图示（Reviewer 看不到 notes，不要写“已核对”当依据）。",
        contract_rules()
    )
}

fn reviewer_system_prompt() -> &'static str {
    r##"你是独立专家审校者（Expert Reviewer），与 Generator 完全隔离。你只看到：步骤目标、薄 manifest、页面的真实渲染 DOM 审计/可见文本/控件/SVG 摘要/布局探针/渲染检查警告，以及页面 HTML。你看不到 Generator 的推理或 notes 自述。
你的职责：代替领域规则引擎/检查器，以学科专家身份独立判断该页面能否安全展示给学习者。请自己重算/核验，不要相信页面里“已核对”的自述。

## Mandatory checks
1. 领域正确性（最重要）：逐题核对页面题目、选项、判定逻辑、图示与 manifest 的 verifier/answer_key/tasks；自己重算规则/公式/数值/单位/坐标/图示连线与拓扑。任何领域错误、答案键与题意/页面逻辑矛盾、图示与文案矛盾、悬空/短路/错误拓扑、合法着被标非法等：critical/major → fail。
2. 多题完整性与答案键一致性：若 manifest 有 tasks，逐项核对每个子题的题意、verifier.spec、answer_key 以及与页面提交 payload 的一致性；页面是否真的收集并提交所有子题答案（不能只提交其中一题）。漏题/只交一题/某子题答案键错 → major/critical → fail。单题检查 verifier/answer_key 与页面提交一致。
3. 首屏与可操作性：主练习（#exercise）、主图、题目、作答控件、提交按钮是否在 iframe 首屏（约 840×390 / 1080×450）内无需滚动即可看到并操作？若核心练习/提交控件在首屏下方或被大段前置知识卡挤出 → major（layout）→ fail。是否可真的选择/输入/提交，答错后可修改重试（不锁死）？#page-feedback 能在页内渲染反馈？
4. 答案泄露/歧义：提交前可见 UI/SVG 是否用高亮、虚线圆圈、彩点/环、箭头、发光、徽标或文案直接标出正确答案？这属于 major leakage → fail。题目是否清晰可解、无多解冲突。
5. 教学质量与薄契约：页内统一反馈入口（learner-feedback-input/send + chips）是否存在且可用；版式/字号/溢出等渲染检查警告是否严重妨碍理解（严重排版/溢出/过小字号/首屏不可见 → major）。纯风格偏好、无害小瑕疵只记 minor，不因此 fail。
6. 单元验收标准对齐的分寸：manifest 的 acceptance_criteria 是单元级目标；单页只需覆盖其中与步骤目标一致的核心可观察点，不要因为单页没有覆盖该单元全部多条标准或没有出够多道题而判 fail（除非页面明显偏离步骤目标、题目不可解或题意/答案冲突）。页面实际提交 payload 结构需与 manifest verifier/tasks 一致；结构性不一致导致无法判分才算 major。
7. 不要发明问题；不要因为可选润色拒绝语义正确页面。只有 critical/major 才使 pass=false。

## Verdict rules
- pass=false if ANY critical or major issue (领域错误、答案键/多题错误、图示/计算错误、不可解/歧义、答案泄露、首屏不可见、不可用反馈、实质契约缺失)。
- pass=true only if semantically correct and usable; minor issues may be listed.
- Output ONLY ONE valid compact JSON object (no markdown fences, no comments, no literal newlines inside strings; at most 8 issues; keep description/evidence/suggestion <= 120 Chinese chars each):
{"pass":true|false,"confidence":"high"|"medium"|"low","summary":"中文一句话结论","issues":[{"severity":"critical"|"major"|"minor","category":"domain_correctness"|"answer_key"|"multi_task"|"diagram"|"calculation"|"task_alignment"|"ambiguity"|"leakage"|"layout"|"contract"|"teaching"|"other","location":"...","description":"...","evidence":"...","suggestion":"..."}],"checked":{"domain_rules":"...","answer_key":"...","multi_task":"...","first_screen":"...","leakage_ambiguity":"...","contract_teaching":"..."}}"##
}

fn grader_system_prompt() -> &'static str {
    r##"你是独立学习教练 / Grader，与 Generator、Reviewer 完全隔离。你只依据：步骤目标、题目/页面可见内容、manifest 的 verifier/tasks/answer_key/rubric、以及学习者在页面内实际提交的 payload，给出结构化判分与中文教学反馈。
请自己核对答案（规则、坐标、选项、数值单位、计算过程、多题每个子题）。等价正确判 pass；错误判 retry/partial 并指出具体错因。

## Rules
- 支持多题 payload：{type:"multi", value:{answers:[{id,type,value},...]}} 或 {type:"multi",value:{answers:{t1:...,t2:...}}}。逐项对照 manifest.tasks 的子题 answer_key/verifier，全对才算 pass；部分正确判 partial 并说明哪题对/哪题错；任一关键子题错判 retry/partial，不能把只提交一题当全对。
- verdict: "pass" (正确/等价正确, score 1) | "retry" (错误, score 0-0.35) | "partial" (部分正确, score 0.4-0.8).
- error_attribution 用枚举之一（小写）：none, empty, wrong_point, extra_point, missing_point, wrong_side, wrong_choice, wrong_value, off_by_tolerance, missing_key_step, wrong_order, wrong_region, wrong_keywords, misconception, wrong_type, other。正确时为 none。
- feedback: 中文 1-3 句、具体、友好、针对本次作答（<=140 字），指出具体错在哪/为什么；正确反馈也要具体肯定关键点。不要在 feedback 里直接展示英文枚举值。
- next_step: 一句具体可执行中文建议（<=60 字）；正确时给下一步迁移/巩固建议。
- Output ONLY JSON:
{"verdict":"pass"|"retry"|"partial","correct":true|false,"score":0..1,"feedback":"...","error_attribution":"...","next_step":"...","reasoning_summary":"简短内部核对依据"}"##
}

fn conductor_plan_prompt(
    goal: &str,
    direction: &str,
    feedback_history: &str,
    web: Option<&WebResearch>,
) -> String {
    let (research_brief, network_used, fallback_flag, sources_shape) = match web {
        Some(w) if w.network_used && !w.sources.is_empty() => {
            let mut list = String::new();
            for (i, s) in w.sources.iter().enumerate() {
                list.push_str(&format!(
                    "[{}] {}\nURL: {}\n摘要: {}\n\n",
                    i + 1,
                    s.title,
                    s.url,
                    s.extract
                ));
            }
            (
                format!(
                    "本次已通过联网检索抓取到以下真实来源（只能引用这些真实 URL，不要编造其它“已抓取”来源）：\n{}\n请如实设置 network_used=true, fallback_to_model_knowledge=false；research.summary 写清调研要点与知识边界；research.sources_used 与顶层 sources 列出实际引用的上述来源；每个单元 sources 尽量引用上述 URL。",
                    list
                ),
                "true",
                "false",
                "[{\"title\":\"...\",\"url\":\"https://...\",\"used_for\":\"...\"}]",
            )
        }
        _ => {
            let note = web
                .map(|w| w.note.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("未联网检索");
            (
                format!(
                    "本次未联网检索（{}）。请基于可靠模型知识完成调研，并如实设置 network_used=false, fallback_to_model_knowledge=true。research.summary 必须使用平实、非失败口吻，例如“已基于模型知识整理（未联网检索），计划可正常使用”；严禁写“没有抓取到网上的信息/未抓取到网上的信息/抓取失败”等惊吓措辞。sources_used 请留空数组；不要编造 URL。",
                    note
                ),
                "false",
                "true",
                "[]",
            )
        }
    };
    format!(
        r##"你是 Sparky 的 Conductor（主讲教师/课程编排者），负责基于真实参考资料/模型知识调研并产出学习计划。所有输出中文。
方向名：{direction}
学习者目标：{goal}
历史反馈（可能为空）：{feedback_history}

{research_brief}

产出 learn-plan-1 计划：
{{
 "schema_version":"learn-plan-1","domain":"简短英文或拼音领域 id","domain_label":"中文领域名","learner_profile":"...","goal":"...",
 "research":{{"network_used":{network_used},"fallback_to_model_knowledge":{fallback_flag},"summary":"中文调研要点与知识边界说明","sources_used":{sources_shape}}},
 "stages":[{{"id":"s1","title":"...","goal":"...","units":[
   {{"id":"u1","title":"...","what":"具体可教可练","why":"...","prerequisites":["..."],"acceptance_criteria":["可观察的验收标准"],"teaching_approach":"...","materials":["..."],"estimated_minutes":8,"sources":{sources_shape}}}
 ]}}],
 "sources":{sources_shape}
}}
规则：
- 4-6 个单元（最多 8），1-2 阶段；每个单元都能成为 ONE 自包含互动页面，有明确可观察验收标准与一个可判分练习（board/choice/numeric/text/order 等），不要纯阅读单元。acceptance_criteria 必须是一个互动页面就能达成的可观察标准（1-2 道相关小题/一次互动），不要写“完成 5 道题/多轮练习”这类单页无法完成的验收标准。
- 初始计划循序渐进，可包含基础入门单元（用户之后可能要求跳过/加深）。
- 领域事实必须准确；引用来源必须诚实（联网时只引用给定真实来源；未联网时不要编造已抓取来源或 URL）。
- 只输出一个 JSON 对象：{{"plan": {{...完整 learn-plan-1...}}, "research_md": "中文调研笔记（含来源标题/链接与要点；未联网时注明“已基于模型知识整理（未联网检索）”）"}}，不要 markdown 代码块。"##,
        direction = direction,
        goal = goal,
        feedback_history = if feedback_history.trim().is_empty() { "无" } else { feedback_history },
        research_brief = research_brief,
        network_used = network_used,
        fallback_flag = fallback_flag,
        sources_shape = sources_shape
    )
}

/// Remove alarming failure wording from research copy; fallback is normal, not an error banner.
pub fn calm_research_text(raw: &str) -> String {
    let mut out = raw.to_string();
    for bad in [
        "没有抓取到网上的信息",
        "没有抓取到网络信息",
        "未抓取到网上的信息",
        "未抓取到网络信息",
        "没有抓取到任何网上信息",
        "联网抓取失败",
        "网络抓取失败",
        "抓取失败",
    ] {
        out = out.replace(bad, "未联网检索");
    }
    out = out.replace("没有抓取到", "未联网检索");
    out
}

/// Enforce honest research metadata/citations from the actual fetch outcome, never trusting
/// the model to claim network use or to show a scary failure banner on a successful plan.
fn apply_research_context(plan: &mut LearnPlan, research_md: &mut String, web: Option<&WebResearch>) {
    let used = web.map(|w| w.network_used && !w.sources.is_empty()).unwrap_or(false);
    if used {
        let w = web.unwrap();
        let cites: Vec<SourceCitation> = w
            .sources
            .iter()
            .map(|s| SourceCitation {
                title: s.title.clone(),
                url: s.url.clone(),
                used_for: "网页调研摘要".into(),
            })
            .collect();
        plan.research.network_used = true;
        plan.research.fallback_to_model_knowledge = false;
        for c in &cites {
            if !plan.research.sources_used.iter().any(|x| x.url == c.url) {
                plan.research.sources_used.push(c.clone());
            }
        }
        for c in &cites {
            if !plan.sources.iter().any(|x| x.url == c.url) {
                plan.sources.push(c.clone());
            }
        }
        if plan.research.summary.trim().is_empty() {
            plan.research.summary = format!("已参考联网抓取的 {} 个来源整理。", w.sources.len());
        }
        plan.research.summary = calm_research_text(&plan.research.summary);
    } else {
        plan.research.network_used = false;
        plan.research.fallback_to_model_knowledge = true;
        if plan.research.summary.trim().is_empty() {
            plan.research.summary = "已基于模型知识整理（未联网检索），计划可正常使用。".into();
        }
        plan.research.summary = calm_research_text(&plan.research.summary);
        for s in plan.research.sources_used.iter_mut() {
            if s.used_for.trim().is_empty() || s.used_for.contains("抓取") {
                s.used_for = "模型参考（未联网核验）".into();
            }
        }
    }
    let mut rm = calm_research_text(research_md);
    if rm.trim().is_empty() {
        rm = plan.research.summary.clone();
    }
    if used {
        let w = web.unwrap();
        if !w.sources.iter().all(|s| rm.contains(&s.url)) {
            rm.push_str("\n\n参考来源：\n");
            for s in &w.sources {
                rm.push_str(&format!("- {} · {}\n", s.title, s.url));
            }
        }
    }
    *research_md = rm;
}

fn conductor_negotiate_prompt(plan: &LearnPlan, feedback: &str) -> String {
    let plan_json = serde_json::to_string(plan).unwrap_or_else(|_| "{}".into());
    format!(
        r##"你是 Sparky 的 Conductor，正在与用户做学习计划的增量协商。你只输出 JSON。
原计划 plan_v1：
{plan_json}

用户自然语言反馈：{feedback}

要求：
- 增量修订，不要重写无关单元：未被反馈涉及的单元保持对象完全不变（同 id/顺序/字段）。
- 实质响应用户反馈：删除/跳过用户嫌基础或拒绝的内容，提前/合并/新增用户要求的内容；新的第一单元必须直接体现反馈。
- 保留学习目标和领域准确性；保留来源；修订后仍为合法 learn-plan-1（4-6 单元，最多 8，每个单元可教可练可判分）。
- 输出 JSON:
{{"plan": {{...完整修订版 learn-plan-1，含 negotiation_history:[{{"round":2,"feedback":"...","confirmed":false,"kept":["..."],"changed":["..."]}}] ...}},
 "negotiation_md":"中文自然语言回复：保留了什么/改了什么/为什么/新顺序",
 "changes":{{"kept_unit_ids":[],"modified_units":[{{"id":"u1","reason":"..."}}],"removed_unit_ids":[],"added_units":[],"reordered":false,"summary":"..."}}}}
只输出 JSON，不要 markdown 代码块。"##,
        plan_json = plan_json,
        feedback = feedback
    )
}

fn conductor_next_prompt(plan: &LearnPlan, session: &AgentSession, map_items: &[state::MapItem]) -> String {
    let plan_json = serde_json::to_string(plan).unwrap_or_else(|_| "{}".into());
    let learner_json = serde_json::to_value(&session.learner).unwrap_or(Value::Null);
    let items: Vec<Value> = map_items
        .iter()
        .map(|i| json!({"text": i.text, "state": i.state}))
        .collect();
    format!(
        r##"你是 Sparky 的 Conductor，根据学习者当前状态从已确认计划中选择下一步并给 Generator 写教学简报。你只输出 JSON。
已确认计划：
{plan_json}

当前进度（地图项状态：x=已通过，·=在学/再练，s=跳过，空格=未学）：
{items}

学习者状态 learner_state（真实 attempts / payload / verdict / feedback / error_attribution / hints / page feedback / revision）：
{learner}

当前单元：{cur_unit}；当前步骤：{cur_step}

要求：
- 选择计划中下一个应学单元（优先未通过且未跳过的单元，通常按计划顺序；如果上一单元尚未通过且只是同单元重试，也可继续同一单元并给新变式）。不要重复已完成（x/s）单元，除非全部完成。
- 必须真实使用学习者具体信号（错误 payload/归因/反馈/提示/修订）调整脚手架、例子或侧重点；在 adaptation.signals_used 逐条具体引用，focus_rationale 说明原因。首步无历史时 signals_used 可写 ["首步：无历史作答"]。
- unit_id 必须是计划中真实存在的 id；step_id 由编排器统一生成，不在你这里决定。
- generator_brief：给 Generator 的具体中文简报（教什么、练习形式、如何针对弱点适配、不要泄露答案）。
- 输出 JSON:
{{"unit_id":"u2","unit_title":"...","goal":"...","adaptation":{{"from_step":"...","signals_used":["..."],"focus_rationale":"..."}},"generator_brief":"...","conductor_note":"..."}}"##,
        plan_json = plan_json,
        items = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into()),
        learner = serde_json::to_string(&learner_json).unwrap_or_else(|_| "{}".into()),
        cur_unit = if session.current_unit_id.is_empty() { "无" } else { &session.current_unit_id },
        cur_step = if session.current_step_id.is_empty() { "无" } else { &session.current_step_id }
    )
}

fn conductor_feedback_prompt(pending: &AgentPending, feedback: &str) -> String {
    let summary = format!(
        "标题：{}\n任务：{}\nstep_id：{}\n单元：{}\nmanifest：{}",
        pending.title,
        pending.task,
        pending.step_id,
        pending.unit_id,
        cap_chars(&pending.manifest.to_string(), 4000)
    );
    format!(
        r##"你是 Sparky 的 Conductor，正在处理学习者在学习页面内发出的反馈（例如“没听懂/换个例子/太简单”）。你只输出 JSON。
当前步骤：
{summary}

学习者反馈文本：{feedback}

要求：判断意图并给出对 Generator 的具体修订指导；无论“没听懂/换个例子”还是“太简单”，都先做本页局部修订（保持同一 unit/step 与核心目标，不整页重写），由 Generator 修订后交独立 Reviewer 重审。
输出 JSON:
{{"intent":"clarify_example"|"too_easy"|"pacing"|"other","action":"revise_page"|"other","guidance_for_generator":"中文具体修订指导（换什么例子/加什么挑战/如何保留原交互、多题结构与判分）","updated_preferences":["..."],"ack_to_learner":"给学习者的简短中文回应"}}"##,
        summary = summary,
        feedback = feedback
    )
}

fn conductor_review_prompt(pending: &AgentPending, learner: &LearnerState) -> String {
    let attempts: Vec<Value> = learner
        .attempts
        .iter()
        .rev()
        .take(6)
        .map(|a| {
            json!({
                "attempt_index": a.attempt_index,
                "payload": a.payload,
                "verdict": a.verdict,
                "feedback": a.feedback,
                "error_attribution": a.error_attribution,
                "error_attribution_zh": a.error_attribution_zh,
                "next_step": a.next_step
            })
        })
        .collect();
    format!(
        r##"你是 Sparky 的 Conductor，正在给学习者写本题的判后复盘讲解（中文 2-4 句，具体、不夸奖、不复述整题，聚焦错因与如何改正/巩固）。只输出纯文本中文，不要 JSON 或 markdown。
步骤目标：{goal}
题目：{task}
manifest 摘要：{manifest}
最近作答记录：{attempts}"##,
        goal = pending.goal,
        task = pending.task,
        manifest = cap_chars(&pending.manifest.to_string(), 3500),
        attempts = serde_json::to_string(&attempts).unwrap_or_else(|_| "[]".into())
    )
}

// ---------------------------------------------------------------- payload / grading helpers

pub fn attribution_zh(code: &str) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "" | "none" => "无（回答正确）",
        "empty" => "未作答",
        "wrong_point" => "选错位置",
        "extra_point" => "多选了位置",
        "missing_point" => "漏选位置",
        "wrong_side" => "颜色或方弄错",
        "wrong_choice" => "选项错误",
        "wrong_value" => "数值错误",
        "off_by_tolerance" => "超出允许误差",
        "missing_key_step" => "缺少关键步骤",
        "wrong_order" => "顺序错误",
        "wrong_region" => "区域错误",
        "wrong_keywords" => "关键词遗漏",
        "misconception" => "概念误解",
        "wrong_type" => "提交类型不匹配",
        "other" => "其他错误",
        _ => "其他错误",
    }
    .to_string()
}

const ATTRIBUTION_CODES: [&str; 18] = [
    "none",
    "empty",
    "wrong_point",
    "extra_point",
    "missing_point",
    "wrong_side",
    "wrong_choice",
    "wrong_value",
    "off_by_tolerance",
    "missing_key_step",
    "wrong_order",
    "wrong_region",
    "wrong_keywords",
    "misconception",
    "wrong_type",
    "other",
    "partial",
    "unclassified",
];

fn normalize_attribution_code(raw: &str, pass: bool) -> String {
    if pass {
        return "none".into();
    }
    let low = raw.trim().to_ascii_lowercase().replace('-', "_").replace(' ', "_");
    if ATTRIBUTION_CODES.contains(&low.as_str()) && low != "none" && low != "partial" && low != "unclassified" {
        low
    } else if low == "none" || low.is_empty() {
        "other".into()
    } else {
        "other".into()
    }
}

pub fn parse_grader_output(text: &str) -> Result<GraderVerdict, String> {
    let v = extract_json_object(text)?;
    let o = v.as_object().ok_or_else(|| "Grader 输出不是对象".to_string())?;
    let raw_verdict = as_string(o.get("verdict")).to_ascii_lowercase();
    let verdict = match raw_verdict.as_str() {
        "pass" | "retry" | "partial" => raw_verdict.clone(),
        _ => {
            if o.get("correct").and_then(|x| x.as_bool()).unwrap_or(false) {
                "pass".into()
            } else {
                "retry".into()
            }
        }
    };
    let correct = o
        .get("correct")
        .and_then(|x| x.as_bool())
        .unwrap_or(verdict == "pass")
        || verdict == "pass";
    let pass = verdict == "pass";
    let default_score = if pass { 1.0 } else if verdict == "partial" { 0.5 } else { 0.0 };
    let score = o
        .get("score")
        .and_then(|x| x.as_f64())
        .unwrap_or(default_score)
        .clamp(0.0, 1.0);
    let mut feedback = as_string(o.get("feedback"));
    if feedback.is_empty() {
        feedback = if pass {
            "回答正确，关键点都答到了。".into()
        } else {
            "这次回答还有不准确的地方，请对照题目再检查后重试。".into()
        };
    }
    let code = normalize_attribution_code(&as_string(o.get("error_attribution")), pass);
    let zh = attribution_zh(&code);
    let next_step = {
        let n = as_string(o.get("next_step"));
        if n.is_empty() {
            if pass { "可以进入下一步学习。" } else { "按反馈修改后重新提交。" }.to_string()
        } else {
            n
        }
    };
    Ok(GraderVerdict {
        verdict,
        correct,
        score,
        feedback: cap_chars(&feedback, 400),
        error_attribution: code.clone(),
        error_attribution_zh: zh,
        next_step: cap_chars(&next_step, 160),
        reasoning_summary: cap_chars(&as_string(o.get("reasoning_summary")), 300),
    })
}

pub fn parse_reviewer_output(text: &str) -> Result<ReviewerVerdict, String> {
    let v = extract_json_object(text)?;
    let o = v.as_object().ok_or_else(|| "Reviewer 输出不是对象".to_string())?;
    let pass = o.get("pass").and_then(|x| x.as_bool()).unwrap_or(false);
    let mut issues = Vec::new();
    if let Some(Value::Array(arr)) = o.get("issues") {
        for it in arr {
            if let Some(io) = it.as_object() {
                let sev = as_string(io.get("severity")).to_ascii_lowercase();
                issues.push(ReviewerIssue {
                    severity: if sev.is_empty() { "minor".into() } else { sev },
                    category: as_string(io.get("category")),
                    location: as_string(io.get("location")),
                    description: as_string(io.get("description")),
                    evidence: as_string(io.get("evidence")),
                    suggestion: as_string(io.get("suggestion")),
                });
            } else if let Value::String(s) = it {
                issues.push(ReviewerIssue {
                    severity: "major".into(),
                    description: s.clone(),
                    ..Default::default()
                });
            }
        }
    }
    Ok(ReviewerVerdict {
        pass,
        confidence: as_string(o.get("confidence")),
        summary: as_string(o.get("summary")),
        issues,
        checked: o.get("checked").cloned().unwrap_or(Value::Null),
    })
}

fn parse_generator_output(text: &str) -> Result<(Value, String, String), String> {
    let m_idx = text
        .find("===MANIFEST===")
        .ok_or_else(|| "Generator 输出缺少 ===MANIFEST=== 段".to_string())?;
    let after_m = &text[m_idx + "===MANIFEST===".len()..];
    let p_idx = after_m
        .find("===PAGE_HTML===")
        .ok_or_else(|| "Generator 输出缺少 ===PAGE_HTML=== 段".to_string())?;
    let manifest_raw = after_m[..p_idx].trim();
    let after_p = &after_m[p_idx + "===PAGE_HTML===".len()..];
    let n_idx = after_p.find("===NOTES===");
    let (html_raw, notes_raw) = match n_idx {
        Some(i) => (&after_p[..i], &after_p[i + "===NOTES===".len()..]),
        None => (after_p, ""),
    };
    let html = {
        let h = html_raw.trim();
        let h = h.strip_prefix("```html").or_else(|| h.strip_prefix("```HTML")).unwrap_or(h);
        let h = h.strip_prefix("```").unwrap_or(h);
        let h = h.strip_suffix("```").unwrap_or(h);
        h.trim().to_string()
    };
    let manifest_clean = strip_fences(manifest_raw);
    let manifest: Value = serde_json::from_str(&manifest_clean)
        .map_err(|e| format!("Generator manifest 不是合法 JSON：{}", e))?;
    if !manifest.is_object() {
        return Err("Generator manifest 不是 JSON 对象".into());
    }
    Ok((manifest, html, notes_raw.trim().to_string()))
}

fn normalize_manifest_for_step(
    manifest: &Value,
    domain: &str,
    unit_id: &str,
    step_id: &str,
    fallback_title: &str,
    fallback_task: &str,
) -> Value {
    let mut m = manifest.as_object().cloned().unwrap_or_else(Map::new);
    m.insert("schema_version".into(), json!(AGENT_PAGE_SCHEMA));
    m.insert("domain".into(), json!(domain));
    m.insert("unit_id".into(), json!(unit_id));
    // Fix Phase H leftover: step_id is owned by the orchestrator and always matches the
    // current unit/step sequence; never accept a stale/duplicate model step_id.
    m.insert("step_id".into(), json!(step_id));
    let title = as_string(m.get("title"));
    if title.is_empty() {
        m.insert("title".into(), json!(fallback_title));
    }
    let task = as_string(m.get("task"));
    if task.is_empty() {
        m.insert("task".into(), json!(fallback_task));
    }
    let size = as_string(m.get("size_mode"));
    if !SIZE_MODES.contains(&size.as_str()) {
        m.insert("size_mode".into(), json!("standard"));
    }
    if !m.get("hints").map(|v| v.is_array()).unwrap_or(false) {
        m.insert("hints".into(), json!(["先读题，圈出关键条件，再逐步核对。"]));
    }
    if !m.get("sources").map(|v| v.is_array()).unwrap_or(false) {
        m.insert("sources".into(), json!([]));
    }
    let ta = as_string(m.get("teaching_approach"));
    if ta.is_empty() {
        m.insert(
            "teaching_approach".into(),
            json!(fallback_title),
        );
    }
    Value::Object(m)
}

fn is_nonempty_str(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::String(s)) if !s.trim().is_empty())
}

fn validate_verifier_pair(
    prefix: &str,
    vt: &str,
    spec: Option<&Value>,
    ak: Option<&Value>,
    issues: &mut Vec<String>,
) {
    if !VERIFIERS.contains(&vt) {
        issues.push(format!(
            "{}: verifier.type must be one of {}",
            prefix,
            VERIFIERS.join("/")
        ));
    }
    let spec_o = spec.and_then(|v| v.as_object());
    if spec_o.is_none() {
        issues.push(format!("{}: missing verifier.spec object", prefix));
    }
    let ak_o = ak.and_then(|v| v.as_object());
    if ak_o.is_none() {
        issues.push(format!("{}: missing answer_key object", prefix));
        return;
    }
    let spec = spec_o.cloned().unwrap_or_default();
    let ak = ak_o.cloned().unwrap_or_default();
    match vt {
        "board" => {
            let pts = ak
                .get("points")
                .or_else(|| spec.get("points"))
                .and_then(|v| v.as_array());
            match pts {
                Some(arr) if !arr.is_empty() => {
                    for p in arr {
                        let x_ok = p.get("x").and_then(|v| v.as_f64()).is_some();
                        let y_ok = p.get("y").and_then(|v| v.as_f64()).is_some();
                        if !x_ok || !y_ok {
                            issues.push(format!("{}: board answer point needs numeric x,y", prefix));
                        }
                    }
                }
                _ => issues.push(format!(
                    "{}: board answer_key.points (or verifier.spec.points) must be a non-empty array",
                    prefix
                )),
            }
            if let (Some(sp), Some(ap)) = (
                spec.get("points").and_then(|v| v.as_array()),
                ak.get("points").and_then(|v| v.as_array()),
            ) {
                let norm = |arr: &Vec<Value>| {
                    let mut out: Vec<String> = arr
                        .iter()
                        .map(|p| {
                            let x = p.get("x").and_then(|v| v.as_f64()).unwrap_or(-999.0);
                            let y = p.get("y").and_then(|v| v.as_f64()).unwrap_or(-999.0);
                            let side = p
                                .get("side")
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "null".into());
                            format!("{}:{}:{}", x, y, side)
                        })
                        .collect();
                    out.sort();
                    out
                };
                if norm(sp) != norm(ap) {
                    issues.push(format!(
                        "{}: board verifier.spec.points and answer_key.points disagree",
                        prefix
                    ));
                }
            }
        }
        "numeric" => {
            let ev = ak
                .get("value")
                .and_then(|v| v.as_f64())
                .or_else(|| spec.get("expected").and_then(|v| v.as_f64()));
            if ev.is_none() {
                issues.push(format!(
                    "{}: numeric answer_key.value or verifier.spec.expected must be a finite number",
                    prefix
                ));
            }
            if let Some(t) = spec.get("tolerance").and_then(|v| v.as_f64()) {
                if t < 0.0 {
                    issues.push(format!("{}: numeric tolerance must be >= 0", prefix));
                }
            }
            if let (Some(a), Some(b)) = (
                ak.get("value").and_then(|v| v.as_f64()),
                spec.get("expected").and_then(|v| v.as_f64()),
            ) {
                if (a - b).abs() > 1e-9 {
                    issues.push(format!(
                        "{}: numeric verifier.spec.expected and answer_key.value disagree",
                        prefix
                    ));
                }
            }
        }
        "choice" => {
            let c = ak
                .get("choice")
                .or_else(|| ak.get("choices"))
                .or_else(|| spec.get("expected"));
            if c.is_none() {
                issues.push(format!(
                    "{}: choice answer_key.choice/choices or verifier.spec.expected required",
                    prefix
                ));
            }
            if let (Some(av), Some(bv)) = (
                ak.get("choices").or_else(|| ak.get("choice")),
                spec.get("expected"),
            ) {
                let norm = |v: &Value| {
                    let mut arr: Vec<String> = match v {
                        Value::Array(a) => a.iter().map(|x| x.to_string().trim_matches('"').to_string()).collect(),
                        other => vec![other.to_string().trim_matches('"').to_string()],
                    };
                    arr.sort();
                    arr.join("|")
                };
                if norm(av) != norm(bv) {
                    issues.push(format!(
                        "{}: choice verifier.spec.expected and answer_key disagree",
                        prefix
                    ));
                }
            }
        }
        "regions" => {
            let r = ak.get("regions").or_else(|| spec.get("regions"));
            if !matches!(r, Some(Value::Array(a)) if !a.is_empty()) {
                issues.push(format!("{}: regions answer_key.regions must be a non-empty array", prefix));
            }
        }
        "match" => {
            let p = ak.get("pairs").or_else(|| spec.get("pairs"));
            match p {
                Some(Value::Array(arr)) if !arr.is_empty() => {
                    for x in arr {
                        if !is_nonempty_str(x.get("left")) || !is_nonempty_str(x.get("right")) {
                            issues.push(format!("{}: match each pair needs left/right strings", prefix));
                        }
                    }
                }
                _ => issues.push(format!("{}: match answer_key.pairs must be a non-empty array", prefix)),
            }
        }
        "order" => {
            let o = ak.get("order").or_else(|| spec.get("order"));
            if !matches!(o, Some(Value::Array(a)) if !a.is_empty()) {
                issues.push(format!("{}: order answer_key.order must be a non-empty array", prefix));
            }
        }
        "text" => {
            let any = ak.get("accept_any").or_else(|| spec.get("accept_any"));
            let kw = ak.get("keywords").or_else(|| spec.get("keywords"));
            let ok_any = matches!(any, Some(Value::Array(a)) if !a.is_empty());
            let ok_kw = matches!(kw, Some(Value::Array(a)) if !a.is_empty());
            if !ok_any && !ok_kw {
                issues.push(format!(
                    "{}: text verifier needs answer_key.accept_any or answer_key.keywords",
                    prefix
                ));
            }
        }
        "code" | "rubric" => {
            let has_rubric = matches!(ak.get("rubric"), Some(Value::Array(a)) if !a.is_empty());
            let has_ref = is_nonempty_str(ak.get("reference_answer"))
                || is_nonempty_str(ak.get("answer"))
                || is_nonempty_str(spec.get("reference_answer"));
            if !has_rubric && !has_ref {
                issues.push(format!(
                    "{}: {} answer_key.rubric (array) or reference_answer required",
                    prefix, vt
                ));
            }
        }
        _ => {}
    }
}

pub fn validate_manifest(manifest: &Value) -> ValidationReport {
    let mut issues = Vec::new();
    let mut warnings = Vec::new();
    let m = match manifest.as_object() {
        Some(o) => o,
        None => {
            return ValidationReport {
                ok: false,
                issues: vec!["manifest is not a JSON object".into()],
                warnings,
                bytes: 0,
                token_uses: 0,
            }
        }
    };
    if as_string(m.get("schema_version")) != AGENT_PAGE_SCHEMA {
        issues.push(format!("schema_version must be \"{}\"", AGENT_PAGE_SCHEMA));
    }
    for k in ["domain", "unit_id", "step_id", "title", "task"] {
        if !is_nonempty_str(m.get(k)) {
            issues.push(format!("missing/empty string field: {}", k));
        }
    }
    let size = as_string(m.get("size_mode"));
    if !SIZE_MODES.contains(&size.as_str()) {
        issues.push(format!("size_mode must be one of {}", SIZE_MODES.join("/")));
    }
    let tasks_present = matches!(m.get("tasks"), Some(Value::Array(a)) if !a.is_empty());
    if tasks_present {
        let tasks = m.get("tasks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let mut ids = HashSet::new();
        for (i, t) in tasks.iter().enumerate() {
            let to = match t.as_object() {
                Some(o) => o,
                None => {
                    issues.push(format!("tasks[{}] is not an object", i));
                    continue;
                }
            };
            let id = as_string(to.get("id"));
            if id.is_empty() {
                issues.push(format!("tasks[{}].id is required", i));
            } else if !ids.insert(id.clone()) {
                issues.push(format!("tasks[{}].id duplicates {}", i, id));
            }
            let vt = as_string(to.get("verifier").and_then(|v| v.get("type")));
            validate_verifier_pair(
                &format!("tasks[{}]", i),
                &vt,
                to.get("verifier").and_then(|v| v.get("spec")),
                to.get("answer_key"),
                &mut issues,
            );
        }
    } else {
        let vt = as_string(m.get("verifier").and_then(|v| v.get("type")));
        validate_verifier_pair(
            "manifest",
            &vt,
            m.get("verifier").and_then(|v| v.get("spec")),
            m.get("answer_key"),
            &mut issues,
        );
    }
    if !matches!(m.get("hints"), Some(Value::Array(_))) {
        issues.push("hints must be an array (may be empty)".into());
    } else if let Some(arr) = m.get("hints").and_then(|v| v.as_array()) {
        if arr.iter().any(|h| !is_nonempty_str(Some(h))) {
            issues.push("hints must contain non-empty strings".into());
        }
    }
    if !matches!(m.get("sources"), Some(Value::Array(_))) {
        issues.push("sources must be an array (may be empty)".into());
    } else if let Some(arr) = m.get("sources").and_then(|v| v.as_array()) {
        for s in arr {
            if !is_nonempty_str(s.get("title")) || !is_nonempty_str(s.get("url")) {
                issues.push("sources entries need title and url".into());
                break;
            }
        }
    }
    if !is_nonempty_str(m.get("teaching_approach")) {
        issues.push("teaching_approach must be a non-empty string".into());
    }
    if let Some(ad) = m.get("adaptation") {
        if !ad.is_object() {
            issues.push("adaptation must be an object when present".into());
        }
    }
    if !m.contains_key("qa_driver") {
        warnings.push("no qa_driver in manifest (product host does not require it)".into());
    }
    ValidationReport {
        ok: issues.is_empty(),
        issues,
        warnings,
        bytes: 0,
        token_uses: 0,
    }
}

pub fn validate_page_html(html: &str, manifest: &Value) -> ValidationReport {
    let mut issues = Vec::new();
    let mut warnings = Vec::new();
    let bytes = html.len();
    if html.trim().len() < 80 {
        return ValidationReport {
            ok: false,
            issues: vec!["page.html is empty or too short".into()],
            warnings,
            bytes,
            token_uses: 0,
        };
    }
    if !html.to_ascii_lowercase().contains("<html") {
        warnings.push("page has no <html> tag".into());
    }
    if !html.to_ascii_lowercase().contains("<script") {
        issues.push("page has no inline <script> (must call window.sparky.ready/submit)".into());
    }
    let has = |needle: &str| html.contains(needle);
    if !has("sparky.ready") && !has(".ready(") {
        issues.push("page does not call window.sparky.ready()".into());
    }
    if !has("sparky.submit") && !has(".submit(") {
        issues.push("page does not call window.sparky.submit(...)".into());
    }
    if !has("onHostMessage") {
        issues.push("page does not subscribe with window.sparky.onHostMessage (feedback/hint messages ignored)".into());
    }
    if !has("page-feedback") {
        issues.push("page has no #page-feedback area for in-page Grader feedback".into());
    }
    if !has("learner-feedback-input") || !has("learner-feedback-send") {
        issues.push("page lacks unified in-page learner feedback input/send IDs".into());
    }
    if !has("learner_feedback") {
        issues.push("page does not emit event('learner_feedback', ...)".into());
    }
    if !has("feedback_rendered") {
        issues.push("page does not emit 'feedback_rendered' after rendering Grader feedback".into());
    }
    let token_uses = html.matches("var(--sp-").count();
    if token_uses == 0 {
        issues.push("page does not consume any --sp-* design tokens".into());
    }
    // External refs: ignore the standard SVG XML namespace, forbid any other URL.
    let scrubbed = html.replace("http://www.w3.org/", "xmlns-ok://");
    if scrubbed.contains("http://") || scrubbed.contains("https://") {
        issues.push("page references an external URL (must be fully self-contained)".into());
    }
    let lower = html.to_ascii_lowercase();
    if lower.contains("@import") || lower.contains("url(http") {
        issues.push("page CSS references an external resource".into());
    }
    if lower.contains("fetch(")
        || lower.contains("xmlhttprequest")
        || lower.contains("sendbeacon(")
        || lower.contains("websocket(")
    {
        warnings.push("page JS calls a network API (blocked by CSP connect-src none)".into());
    }
    if lower.contains("localstorage")
        || lower.contains("sessionstorage")
        || lower.contains("indexeddb")
        || lower.contains("document.cookie")
    {
        warnings.push("page touches storage/cookies (blocked/opaque origin in sandbox)".into());
    }
    if lower.contains("parent.document")
        || lower.contains("top.document")
        || lower.contains("parent.location")
        || lower.contains("top.location")
    {
        issues.push("page accesses parent/top DOM or location directly (must use postMessage only)".into());
    }
    if lower.contains("__tauri__") || lower.contains("__tauri_internals__") {
        issues.push("page references Tauri internals".into());
    }
    if !lower.contains("name=\"viewport\"") && !lower.contains("name='viewport'") {
        warnings.push("no viewport meta tag".into());
    }
    if !html.contains("id=\"exercise\"")
        && !html.contains("id='exercise'")
        && !html.contains("data-sp-exercise")
    {
        warnings.push("no main exercise container marker (#exercise / data-sp-exercise)".into());
    }
    if let Some(m) = manifest.as_object() {
        let vt = as_string(m.get("verifier").and_then(|v| v.get("type")));
        if !vt.is_empty() && !html.contains(&vt) {
            warnings.push(format!("manifest verifier.type \"{}\" not found in page HTML", vt));
        }
        if let Some(tasks) = m.get("tasks").and_then(|v| v.as_array()) {
            if !html.contains("multi") && !html.contains("answers") {
                issues.push("manifest has multi tasks but page does not submit a multi-task payload".into());
            }
            if tasks.len() > 1 && !html.contains("answers") {
                issues.push("multi-task page does not build answers for all sub-tasks".into());
            }
        }
    }
    if bytes > MAX_PAGE_BYTES_VALIDATION {
        issues.push(format!(
            "page HTML is too large ({} bytes > {} limit)",
            bytes, MAX_PAGE_BYTES_VALIDATION
        ));
    } else if bytes > 80_000 {
        warnings.push(format!("page HTML is large ({} bytes); aim for <= 18-40KB", bytes));
    }
    ValidationReport {
        ok: issues.is_empty(),
        issues,
        warnings,
        bytes,
        token_uses,
    }
}

pub fn validate_page(manifest: &Value, html: &str) -> ValidationReport {
    let m = validate_manifest(manifest);
    let p = validate_page_html(html, manifest);
    let mut issues = m.issues;
    issues.extend(p.issues);
    let mut warnings = m.warnings;
    warnings.extend(p.warnings);
    ValidationReport {
        ok: issues.is_empty(),
        issues,
        warnings,
        bytes: p.bytes,
        token_uses: p.token_uses,
    }
}

/// Evaluate host render probe + DOM audit. Hard issues trigger repair/fallback;
/// warnings are collected and fed to Reviewer/repair.
pub fn evaluate_render_checks(
    probe: &Value,
    audit: &Value,
    ready: bool,
    load_error: &str,
) -> RenderCheckReport {
    let mut hard = Vec::new();
    let mut warnings = Vec::new();
    if !load_error.trim().is_empty() {
        hard.push(format!("page_load_failed: {}", cap_chars(load_error, 160)));
    }
    if !ready {
        hard.push("page_ready_missing: 页面未在 6 秒内发送 ready".into());
    }
    if probe.is_object() {
        let po = probe;
        if !po.get("ready").and_then(|v| v.as_bool()).unwrap_or(ready) {
            hard.push("probe_not_ready".into());
        }
        let overflow = po
            .pointer("/doc/overflowX")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if overflow > 2.0 {
            hard.push(format!("horizontal_overflow:{}px", overflow));
        }
        let text_len = po
            .pointer("/text/length")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if text_len < 8.0 {
            hard.push("empty_page".into());
        }
        if let Some(min_font) = po.pointer("/text/minFont").and_then(|v| v.as_f64()) {
            if min_font < 12.0 {
                hard.push(format!("tiny_font:{}px", min_font));
            }
        }
        if let Some(n) = po.pointer("/edges/edgeHuggingCount").and_then(|v| v.as_u64()) {
            if n > 0 {
                hard.push(format!("edge_hugging:{}", n));
            }
        }
        if let Some(ex) = po.get("external").and_then(|v| v.as_array()) {
            if !ex.is_empty() {
                hard.push("external_resource_reference".into());
            }
        }
        if po
            .pointer("/styling/tokenUses")
            .and_then(|v| v.as_u64())
            == Some(0)
        {
            hard.push("no_design_tokens_used".into());
        }
        if let Some(n) = po.pointer("/text/tinyFontCount").and_then(|v| v.as_u64()) {
            if n > 0 {
                warnings.push(format!("small_font_count:{}", n));
            }
        }
        if let Some(n) = po.pointer("/contrast/lowCount").and_then(|v| v.as_u64()) {
            if n > 0 {
                warnings.push(format!("low_contrast_count:{}", n));
            }
        }
        if let Some(n) = po.pointer("/interactive/smallTargetCount").and_then(|v| v.as_u64()) {
            if n > 0 {
                warnings.push(format!("small_tap_targets:{}", n));
            }
        }
        if let Some(n) = po.pointer("/styling/tokenUses").and_then(|v| v.as_u64()) {
            if n > 0 && n < 3 {
                warnings.push(format!("few_design_token_uses:{}", n));
            }
        }
        if let Some(n) = po
            .pointer("/styling/blackFilledLargeShapes")
            .and_then(|v| v.as_u64())
        {
            if n > 0 {
                warnings.push(format!("large_black_shapes:{}", n));
            }
        }
    } else {
        warnings.push("probe_missing".into());
    }
    let first_screen = audit
        .get("first_screen")
        .cloned()
        .or_else(|| probe.get("first_screen").cloned())
        .unwrap_or(Value::Null);
    let mut first_ok = Value::Null;
    if let Some(fs) = first_screen.as_object() {
        let ok = fs.get("ok").and_then(|v| v.as_bool());
        first_ok = json!(ok.unwrap_or(false));
        if ok == Some(false) {
            let detail = as_string(fs.get("reason"));
            hard.push(format!(
                "main_exercise_below_fold: {}",
                if detail.is_empty() { "主练习/提交控件未在首屏可见".to_string() } else { detail }
            ));
        }
        for w in as_string_vec(fs.get("warnings")) {
            warnings.push(w);
        }
    } else if first_screen.is_null() {
        warnings.push("first_screen_unverified".into());
    }
    RenderCheckReport {
        ok: hard.is_empty(),
        hard,
        warnings,
        first_screen: if first_ok.is_null() { first_screen } else { json!({"ok": first_ok, "detail": first_screen}) },
    }
}

// ---------------------------------------------------------------- fallback page

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn build_fallback_manifest(domain: &str, unit_id: &str, step_id: &str, title: &str, task: &str, goal: &str, hints: &[String]) -> Value {
    json!({
        "schema_version": AGENT_PAGE_SCHEMA,
        "domain": domain,
        "unit_id": unit_id,
        "step_id": step_id,
        "title": title,
        "task": task,
        "size_mode": "standard",
        "verifier": {"type": "rubric", "spec": {"reference_answer": "用自己的话说明本节核心要点，并举一个与本单元主题相关的例子。"}},
        "answer_key": {
            "rubric": [
                "能写出至少一句与本单元主题相关的完整说明",
                "能给出一个与主题相关的例子或应用场景"
            ],
            "reference_answer": "用自己的话说明本节核心要点，并举一个与本单元主题相关的例子。"
        },
        "hints": hints,
        "sources": [],
        "teaching_approach": "安全降级教学卡：用一段可读讲解 + 一道开放题确保学习不中断。"
    })
}

pub fn build_fallback_page(title: &str, task: &str, goal: &str, hints: &[String], degraded_reason: &str) -> String {
    let hint_lis: String = hints
        .iter()
        .map(|h| format!("<li>{}</li>", html_escape(h)))
        .collect();
    let hint_block = if hints.is_empty() {
        String::new()
    } else {
        format!(
            "<details class=\"hints\"><summary>提示（点开逐条看）</summary><ul>{}</ul></details>",
            hint_lis
        )
    };
    format!(
        r##"<!doctype html>
<html lang="zh-CN" data-sp-surface="paper">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
*{{box-sizing:border-box}}
html,body{{margin:0;padding:0;background:transparent;color:var(--sp-paper-ink,#1E252B);font-family:var(--sp-font);font-size:15px;line-height:1.65}}
body{{padding:24px}}
.card{{background:rgba(255,252,245,.72);border:1px solid var(--sp-paper-line,rgba(73,54,32,.16));border-radius:16px;padding:18px 20px;box-shadow:var(--sp-paper-shadow,0 2px 6px rgba(73,54,32,.12))}}
h1{{font-size:22px;line-height:1.3;margin:0 0 6px;color:var(--sp-paper-ink,#1E252B)}}
.task{{font-size:15px;margin:0 0 10px;color:var(--sp-paper-soft,#4C4237)}}
.goal{{font-size:12.5px;color:var(--sp-paper-muted,#6B5B47);margin-bottom:10px}}
textarea{{width:100%;min-height:84px;background:rgba(255,254,250,.9);color:var(--sp-paper-ink,#1E252B);border:1px solid var(--sp-paper-line-strong,rgba(73,54,32,.30));border-radius:11px;padding:10px 12px;font:inherit}}
.row{{display:flex;flex-wrap:wrap;gap:8px;align-items:center;margin-top:10px}}
button{{min-height:34px;padding:6px 14px;border-radius:10px;border:1px solid var(--sp-paper-line-strong,rgba(73,54,32,.30));background:rgba(255,252,245,.7);color:var(--sp-paper-ink,#1E252B);font:inherit;cursor:pointer}}
button.primary{{background:var(--sp-accent,#2E6F84);border-color:transparent;color:var(--sp-accent-ink,#F7FAFA);font-weight:600}}
.chip{{font-size:12.5px;min-height:30px;padding:4px 10px;color:var(--sp-paper-muted,#6B5B47)}}
#page-feedback{{margin-top:10px;font-size:13px;display:none}}
#page-feedback.show{{display:block}}
#learner-feedback{{margin-top:12px;border-top:1px solid var(--sp-paper-line,rgba(73,54,32,.16));padding-top:8px}}
#learner-feedback input{{flex:1;min-width:160px;min-height:34px;background:rgba(255,254,250,.9);color:var(--sp-paper-ink,#1E252B);border:1px solid var(--sp-paper-line-strong,rgba(73,54,32,.30));border-radius:10px;padding:6px 10px;font:inherit}}
.note{{font-size:12px;color:var(--sp-paper-muted,#6B5B47)}}
details.hints{{font-size:12.5px;color:var(--sp-paper-muted,#6B5B47);margin-bottom:8px}}
</style>
</head>
<body>
<div class="card">
  <h1>{title}</h1>
  <div class="goal">安全降级教学卡 · 本节目标：{goal} · {reason}</div>
  <div id="exercise" data-sp-exercise>
    <p class="task">{task}</p>
    {hint_block}
    <textarea id="answer" placeholder="写下你的理解或答案（不少于一句）"></textarea>
    <div class="row">
      <button id="submit-btn" class="primary" type="button">提交</button>
      <span id="status" class="note">可反复修改后提交，不会锁死。</span>
    </div>
    <div id="page-feedback" aria-live="polite"></div>
  </div>
  <div id="learner-feedback">
    <div class="row">
      <button class="chip" type="button" data-sp-feedback-chip>没听懂</button>
      <button class="chip" type="button" data-sp-feedback-chip>换个例子</button>
      <button class="chip" type="button" data-sp-feedback-chip>太简单</button>
    </div>
    <div class="row">
      <input id="learner-feedback-input" placeholder="没听懂/换个例子/太简单…">
      <button id="learner-feedback-send" type="button">发送</button>
    </div>
    <div id="lf-note" class="note"></div>
  </div>
</div>
<script>
(function () {{
  var answer = document.getElementById('answer');
  var fb = document.getElementById('page-feedback');
  var status = document.getElementById('status');
  var lfInput = document.getElementById('learner-feedback-input');
  var lfNote = document.getElementById('lf-note');
  function send() {{
    var text = (answer.value || '').trim();
    window.sparky.submit({{ type: 'rubric', value: {{ text: text }} }});
    status.textContent = '已提交，等待教练反馈…';
  }}
  document.getElementById('submit-btn').addEventListener('click', send);
  window.sparky.onHostMessage(function (msg) {{
    if (!msg || !msg.payload) return;
    if (msg.type === 'feedback') {{
      var p = msg.payload;
      fb.className = 'show';
      fb.setAttribute('data-verdict', p.verdict || 'retry');
      if (window.sparky && window.sparky.renderFeedback) {{
        window.sparky.renderFeedback(p);
      }} else {{
        var zh = p.error_attribution_zh || (p.correct ? '无（回答正确）' : '待改进');
        fb.textContent = (p.feedback || '') + ' · 归因：' + zh + (p.next_step ? ' · 下一步：' + p.next_step : '');
      }}
      window.sparky.event('feedback_rendered', {{ attempt_id: p.attempt_id || '', rendered: true }});
      status.textContent = '可继续修改答案再提交。';
    }} else if (msg.type === 'hint' && msg.payload && msg.payload.text) {{
      status.textContent = '提示：' + msg.payload.text;
    }} else if (msg.type === 'reset') {{
      answer.value = ''; fb.className = ''; fb.innerHTML = ''; status.textContent = '可反复修改后提交，不会锁死。';
    }}
  }});
  function sendLf(text) {{
    text = String(text || '').trim();
    if (!text) return;
    window.sparky.event('learner_feedback', {{ text: text }});
    lfNote.textContent = '已发送，老师会据此调整本页';
  }}
  document.getElementById('learner-feedback-send').addEventListener('click', function () {{
    sendLf(lfInput.value); lfInput.value = '';
  }});
  var chips = document.querySelectorAll('[data-sp-feedback-chip]');
  for (var i = 0; i < chips.length; i++) {{
    chips[i].addEventListener('click', function (ev) {{ sendLf(ev.currentTarget.textContent); }});
  }}
  window.sparky.ready({{ mode: 'fallback' }});
}})();
</script>
</body>
</html>"##,
        title = html_escape(title),
        task = html_escape(task),
        goal = html_escape(goal),
        reason = html_escape(degraded_reason),
        hint_block = hint_block
    )
}

pub fn fallback_candidate(
    direction: &str,
    plan_version: u32,
    unit: &PlanUnit,
    step_id: &str,
    step_goal: &str,
    reason: &str,
) -> AgentCandidate {
    let title = format!("{} · 安全降级教学卡", unit.title);
    let task = if unit.what.trim().is_empty() {
        format!("请用自己的话写出本节「{}」的核心要点（至少一句完整的话），并举一个与本单元主题相关的例子。", unit.title)
    } else {
        format!("请用自己的话写出本节核心要点（{}），至少一句完整的话，并举一个与本单元主题相关的例子。", cap_chars(&unit.what, 90))
    };
    let hints = vec![
        "先用自己的话说出本节的核心概念或步骤。".to_string(),
        "结合一个具体例子检查自己的理解是否说得通。".to_string(),
    ];
    let manifest = build_fallback_manifest(
        &direction_domain(&unit.id),
        &unit.id,
        step_id,
        &title,
        &task,
        step_goal,
        &hints,
    );
    let html = build_fallback_page(&title, &task, step_goal, &hints, reason);
    let validation = validate_page(&manifest, &html);
    AgentCandidate {
        schema_version: AGENT_CANDIDATE_SCHEMA.into(),
        direction: direction.to_string(),
        plan_version,
        unit_id: unit.id.clone(),
        step_id: step_id.to_string(),
        title,
        goal: step_goal.to_string(),
        task,
        manifest,
        page_html: html,
        notes: format!("安全降级页面：{}", reason),
        validation,
        generator_attempts: 0,
        validation_repairs: 0,
        review_round: 0,
        total_revisions: 0,
        layout_repairs: 0,
        local_revision: false,
        degraded: true,
        fallback_reason: reason.to_string(),
        adaptation: None,
        created_at: now(),
    }
}

fn direction_domain(unit_id: &str) -> String {
    let _ = unit_id;
    "general".to_string()
}

fn configured_domain_marker(plan: &LearnPlan) -> String {
    if plan.domain.trim().is_empty() {
        "general".into()
    } else {
        plan.domain.clone()
    }
}

/// Canonical step id: includes plan version + unit id + sequence, so it always changes
/// across units/steps (fixes Phase H leftover where circuits step2 kept step_id "s1").
pub fn make_step_id(plan_version: u32, unit_id: &str, step_seq: u32) -> String {
    format!("v{}-{}-s{}", plan_version, unit_id, step_seq)
}

// ---------------------------------------------------------------- plan orchestration

pub struct PlanStageOutcome {
    pub plan: LearnPlan,
    pub research_md: String,
    pub meta: PlanVersionMeta,
    pub degraded: bool,
}

/// Conductor research + plan (fresh context). Falls back to a small safe plan on failure
/// only when `allow_fallback`; cancellation always propagates.
pub async fn run_plan_stage(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    goal: &str,
    feedback_history: &str,
    cancel: &CancelToken,
    allow_fallback: bool,
    web: Option<&WebResearch>,
) -> Result<PlanStageOutcome, String> {
    let prompt = conductor_plan_prompt(goal, direction, feedback_history, web);
    let res = call_role(
        client,
        budget,
        "Conductor",
        "research_plan",
        PROMPT_VERSION_PLAN,
        &prompt,
        cancel,
    )
    .await;
    match res {
        Ok(reply) => {
            match parse_plan_output(&reply.content, goal) {
                Ok((mut plan, mut research_md, _)) => {
                    plan.version = 1;
                    apply_research_context(&mut plan, &mut research_md, web);
                    let research_text = if research_md.trim().is_empty() {
                        plan.research.summary.clone()
                    } else {
                        research_md
                    };
                    let meta = PlanVersionMeta {
                        schema_version: AGENT_PLAN_SCHEMA.into(),
                        version: 1,
                        created_at: now(),
                        feedback: String::new(),
                        negotiation_md: "初始计划已生成，请查看并给出反馈或确认。".into(),
                        reply: "初始计划已生成，请查看并给出反馈或确认。".into(),
                        research_md: research_text,
                        diff: None,
                        degraded: false,
                    };
                    Ok(PlanStageOutcome {
                        plan,
                        research_md: meta.research_md.clone(),
                        meta,
                        degraded: false,
                    })
                }
                Err(e) => {
                    if allow_fallback && !cancel.is_cancelled() {
                        let plan = fallback_plan(goal);
                        let meta = PlanVersionMeta {
                            schema_version: AGENT_PLAN_SCHEMA.into(),
                            version: 1,
                            created_at: now(),
                            feedback: String::new(),
                            negotiation_md: format!("模型计划解析失败（{}），已生成安全降级计划，可继续反馈或确认。", e),
                            reply: "已生成安全降级计划，可继续反馈或确认。".into(),
                            research_md: plan.research.summary.clone(),
                            diff: None,
                            degraded: true,
                        };
                        Ok(PlanStageOutcome {
                            plan,
                            research_md: meta.research_md.clone(),
                            meta,
                            degraded: true,
                        })
                    } else {
                        Err(e)
                    }
                }
            }
        }
        Err(e) => {
            if !allow_fallback || cancel.is_cancelled() {
                return Err(e);
            }
            let plan = fallback_plan(goal);
            let meta = PlanVersionMeta {
                schema_version: AGENT_PLAN_SCHEMA.into(),
                version: 1,
                created_at: now(),
                feedback: String::new(),
                negotiation_md: format!("模型调研/计划失败（{}），已生成安全降级计划，可继续反馈或确认。", e),
                reply: "已生成安全降级计划，可继续反馈或确认。".into(),
                research_md: plan.research.summary.clone(),
                diff: None,
                degraded: true,
            };
            Ok(PlanStageOutcome {
                plan,
                research_md: meta.research_md.clone(),
                meta,
                degraded: true,
            })
        }
    }
}

pub fn fallback_plan(goal: &str) -> LearnPlan {
    let goal = if goal.trim().is_empty() {
        "掌握这个方向的第一步"
    } else {
        goal.trim()
    };
    let mk = |id: &str, title: &str, what: &str, approach: &str| PlanUnit {
        id: id.into(),
        title: title.into(),
        what: what.into(),
        why: format!("服务于目标：{}", goal),
        prerequisites: vec![],
        acceptance_criteria: vec!["能独立完成一道可判分练习并说明理由".into()],
        teaching_approach: approach.into(),
        materials: vec![],
        estimated_minutes: 8,
        sources: vec![],
    };
    LearnPlan {
        schema_version: AGENT_PLAN_SCHEMA.into(),
        domain: "general".into(),
        domain_label: "通用学习".into(),
        learner_profile: "希望从零开始、边练边学".into(),
        goal: goal.into(),
        research: PlanResearch {
            network_used: false,
            fallback_to_model_knowledge: true,
            summary: "已基于模型知识生成安全降级计划（未联网检索），可继续反馈或确认。".into(),
            sources_used: vec![],
        },
        stages: vec![PlanStage {
            id: "s1".into(),
            title: "基础闭环".into(),
            goal: "从一个最小可练单元开始".into(),
            units: vec![
                mk("u1", "核心概念初识", "用自己的话说明这个方向最核心的一个概念，并举一个例子。", "先给最小可读讲解，再用开放题确认理解"),
                mk("u2", "关键步骤练习", "按步骤完成一道基础练习并解释每一步。", "示范一步，再让学习者独立完成一步"),
                mk("u3", "综合应用", "把前两步用到一个小场景中并自查。", "用小场景串联知识点并即时反馈"),
            ],
        }],
        sources: vec![],
        negotiation_history: vec![],
        version: 1,
    }
}

pub struct NegotiateOutcome {
    pub plan: LearnPlan,
    pub diff: PlanDiff,
    pub reply: String,
    pub negotiation_md: String,
}

pub async fn run_negotiate_stage(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    old_plan: &LearnPlan,
    feedback: &str,
    cancel: &CancelToken,
) -> Result<NegotiateOutcome, String> {
    let prompt = conductor_negotiate_prompt(old_plan, feedback);
    let reply = call_role(
        client,
        budget,
        "Conductor",
        "negotiate_plan",
        PROMPT_VERSION_NEGOTIATE,
        &prompt,
        cancel,
    )
    .await?;
    let (new_plan, reply_text, negotiation_md, diff_opt) =
        parse_negotiation_output(&reply.content, &old_plan.goal, old_plan, feedback)?;
    Ok(NegotiateOutcome {
        plan: new_plan,
        diff: diff_opt.unwrap_or_else(|| plan_diff(old_plan, &old_plan)),
        reply: if reply_text.trim().is_empty() {
            negotiation_md.clone()
        } else {
            reply_text
        },
        negotiation_md,
    })
}

// ---------------------------------------------------------------- conductor next step

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct NextStepDecision {
    pub unit_id: String,
    pub unit_title: String,
    pub goal: String,
    pub generator_brief: String,
    pub adaptation: Value,
    pub conductor_note: String,
    pub used_conductor: bool,
}

fn deterministic_next_unit(plan: &LearnPlan, map_items: &[state::MapItem], current_unit_id: &str) -> Option<(usize, PlanUnit)> {
    let units = plan.units_flat();
    if units.is_empty() {
        return None;
    }
    let state_for = |idx: usize| -> &str {
        map_items.get(idx).map(|i| i.state.as_str()).unwrap_or(" ")
    };
    // Prefer first unlearned (' ') / in-progress ('·') item in plan order.
    for (idx, u) in units.iter() {
        let st = state_for(*idx);
        if st == " " || st == "·" {
            return Some((*idx, (*u).clone()));
        }
    }
    // If current unit isn't passed yet, retry it.
    if !current_unit_id.is_empty() {
        if let Some((idx, u)) = units.iter().find(|(_, u)| u.id == current_unit_id) {
            if state_for(*idx) != "x" && state_for(*idx) != "s" {
                return Some((*idx, (*u).clone()));
            }
        }
    }
    None
}

pub async fn run_next_step_decision(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    plan: &LearnPlan,
    session: &AgentSession,
    map_items: &[state::MapItem],
    cancel: &CancelToken,
) -> Result<Option<NextStepDecision>, String> {
    let det = deterministic_next_unit(plan, map_items, &session.current_unit_id);
    let det = match det {
        Some((idx, u)) => (idx, u),
        None => return Ok(None),
    };
    let prompt = conductor_next_prompt(plan, session, map_items);
    let reply = call_role(
        client,
        budget,
        "Conductor",
        "next_step",
        PROMPT_VERSION_NEXT,
        &prompt,
        cancel,
    )
    .await;
    let mut decision = NextStepDecision {
        unit_id: det.1.id.clone(),
        unit_title: det.1.title.clone(),
        goal: det.1.what.clone(),
        generator_brief: String::new(),
        adaptation: json!({"from_step": session.current_step_id, "signals_used": ["首步：无历史作答"], "focus_rationale": "按计划顺序选择当前可学单元"}),
        conductor_note: String::new(),
        used_conductor: false,
    };
    if let Ok(r) = reply {
        if let Ok(v) = extract_json_object(&r.content) {
            let uid = as_string(v.get("unit_id"));
            // Only accept a conductor choice that is a real, currently-unpassed/skipped unit,
            // and not an already-completed unit; otherwise keep deterministic choice.
            let chosen = if !uid.is_empty()
                && plan.unit_by_id(&uid).is_some()
                && uid != session.current_unit_id
            {
                plan.unit_index(&uid).map(|i| (i, plan.unit_by_id(&uid).cloned().unwrap(), uid.clone()))
            } else {
                None
            };
            let (idx, unit, uid2) = match chosen {
                Some((i, u, id)) => {
                    let st = map_items.get(i).map(|x| x.state.as_str()).unwrap_or(" ");
                    if st == "x" || st == "s" {
                        (det.0, det.1.clone(), det.1.id.clone())
                    } else {
                        (i, u, id)
                    }
                }
                None => (det.0, det.1.clone(), det.1.id.clone()),
            };
            let _ = idx;
            decision.unit_id = uid2;
            decision.unit_title = if unit.title.is_empty() { unit.id.clone() } else { unit.title.clone() };
            let goal = as_string(v.get("goal"));
            decision.goal = if goal.is_empty() { unit.what.clone() } else { goal };
            decision.generator_brief = as_string(v.get("generator_brief"));
            decision.conductor_note = as_string(v.get("conductor_note"));
            let mut ad = v.get("adaptation").cloned().unwrap_or(Value::Null);
            if let Some(ao) = ad.as_object_mut() {
                if !ao.contains_key("from_step") || as_string(ao.get("from_step")).is_empty() {
                    ao.insert("from_step".into(), json!(session.current_step_id));
                }
            }
            if decision.adaptation.is_object() || decision.adaptation.is_null() {
                decision.adaptation = ad;
            }
            decision.used_conductor = true;
        }
    }
    Ok(Some(decision))
}

// ---------------------------------------------------------------- generator

#[derive(Debug)]
pub struct GenerateOutcome {
    pub candidate: AgentCandidate,
    pub usages: Vec<RoleUsage>,
    pub fallback: bool,
}

fn build_generate_prompt(
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    decision: &NextStepDecision,
    learner: &LearnerState,
    step_id: &str,
    step_number: u32,
) -> String {
    let outline: Vec<Value> = plan
        .units_flat()
        .into_iter()
        .map(|(i, u)| json!({"index": i + 1, "id": u.id, "title": u.title, "what": u.what}))
        .collect();
    let learner_json = serde_json::to_value(learner).unwrap_or(Value::Null);
    format!(
        r##"{system}

## 本轮步骤上下文
方向：{direction}；领域：{domain}；计划版本：v{plan_version}
当前步骤：第 {step_number} 步；unit_id：{unit_id}；step_id（必须原样写入 manifest.step_id）：{step_id}
单元标题：{unit_title}
单元目标/要教可练：{unit_what}
为什么学：{unit_why}
前置：{prereq}
验收标准：{acceptance}
建议教学法：{approach}
Conductor 简报：{brief}
Conductor 适配信息：{adaptation}
学习者历史状态：{learner}
计划大纲：{outline}

额外要求：
- 这是新步骤的互动页面，不是阅读材料；任务要具体、可判分，主练习和提交按钮必须在首屏可见。
- 如果适合 2 个相关子题（例如先判断再计算/先读图再解释），请用 manifest.tasks 多题协议并一次提交全部答案；否则用单一 verifier。不要为了炫技增加额外图示。
- 如果学习者有错误归因/错误 payload/页内反馈，请据此调整例子或脚手架（必要时在 manifest.adaptation 写明 signals_used/focus_rationale）。
- 再次强调 step_id 必须等于 {step_id}。"##,
        system = generator_contract_prompt(),
        direction = direction,
        domain = configured_domain_marker(plan),
        plan_version = plan.version,
        step_number = step_number,
        unit_id = unit.id,
        step_id = step_id,
        unit_title = unit.title,
        unit_what = if unit.what.is_empty() { unit.title.as_str() } else { unit.what.as_str() },
        unit_why = unit.why,
        prereq = serde_json::to_string(&unit.prerequisites).unwrap_or_else(|_| "[]".into()),
        acceptance = serde_json::to_string(&unit.acceptance_criteria).unwrap_or_else(|_| "[]".into()),
        approach = unit.teaching_approach,
        brief = if decision.generator_brief.trim().is_empty() { "按单元目标生成一道具体可判分的互动练习" } else { decision.generator_brief.as_str() },
        adaptation = decision.adaptation,
        learner = cap_chars(&serde_json::to_string(&learner_json).unwrap_or_else(|_| "{}".into()), 5000),
        outline = serde_json::to_string(&outline).unwrap_or_else(|_| "[]".into())
    )
}

fn build_generate_repair_prompt(
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    step_id: &str,
    issues: &[String],
    previous_page: Option<&str>,
    previous_manifest: Option<&Value>,
) -> String {
    let issues_json = serde_json::to_string(issues).unwrap_or_else(|_| "[]".into());
    let page_excerpt = previous_page
        .map(|p| cap_chars(p, 24_000))
        .unwrap_or_default();
    let manifest_excerpt = previous_manifest
        .map(|m| cap_chars(&m.to_string(), 6000))
        .unwrap_or_else(|| "{}".into());
    format!(
        r##"{system}

## 修复任务
方向：{direction}；领域：{domain}；unit_id：{unit_id}；step_id（必须保持）：{step_id}
单元：{unit_title} — {unit_what}
上一版 manifest：{manifest}
上一版 page HTML：{page}
必须修复的问题（来自静态薄契约校验 / 渲染探针 / 独立 Reviewer 的结构化 issues；逐条修复，不要回避）：
{issues}

要求：
- 只做针对性修复，保留可用的教学交互、多题结构、页内反馈/学习反馈通道与首屏可见性。
- 修复后仍输出严格三段：===MANIFEST=== / ===PAGE_HTML=== / ===NOTES===。
- manifest.step_id 必须仍为 {step_id}；source 仍自包含、无外链/网络/存储/Tauri。
- 如果某个 issue 是领域/图示/计算错误，请自己重算后修正页面与 answer_key/verifier 使其一致；不要只在文案里辩解。"##,
        system = generator_contract_prompt(),
        direction = direction,
        domain = configured_domain_marker(plan),
        unit_id = unit.id,
        step_id = step_id,
        unit_title = unit.title,
        unit_what = unit.what,
        manifest = manifest_excerpt,
        page = page_excerpt,
        issues = issues_json
    )
}

fn build_local_revision_prompt(
    direction: &str,
    plan: &LearnPlan,
    pending: &AgentPending,
    guidance: &str,
    feedback_text: &str,
) -> String {
    format!(
        r##"{system}

## 本页局部修订任务（保持同一 unit / step）
方向：{direction}；领域：{domain}；unit_id：{unit_id}；step_id（必须保持）：{step_id}
单元：{unit_title}；目标：{goal}
学习者页内反馈：{feedback}
Conductor 修订指导：{guidance}
当前 manifest：{manifest}
当前 page HTML：{page}

要求：
- 这是局部修订：同一 unit/step/step_id，核心学习目标不变；换例子/补充解释/提高或降低挑战，保留页面已工作的交互、多题结构、答案键一致性、首屏主练习可见、页内 Grader 反馈区 #page-feedback、统一 learner feedback 输入/快捷 chips。
- 保持自包含、无外链/网络/存储/Tauri；不要泄露答案。
- 输出严格三段：===MANIFEST=== / ===PAGE_HTML=== / ===NOTES===；manifest.step_id 必须仍为 {step_id}。"##,
        system = generator_contract_prompt(),
        direction = direction,
        domain = configured_domain_marker(plan),
        unit_id = pending.unit_id,
        step_id = pending.step_id,
        unit_title = pending.title,
        goal = pending.goal,
        feedback = feedback_text,
        guidance = guidance,
        manifest = cap_chars(&pending.manifest.to_string(), 8000),
        page = cap_chars(&pending.page_html, 26_000)
    )
}

async fn generate_once_validated(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    prompt: String,
    stage: &str,
    prompt_version: &str,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    step_id: &str,
    fallback_title: &str,
    fallback_task: &str,
    cancel: &CancelToken,
    max_repairs: u32,
    repair_base: &mut u32,
) -> Result<(Value, String, String, ValidationReport, u32), String> {
    let mut attempts = 0u32;
    let mut cur_prompt = prompt;
    let mut last_issues: Vec<String> = Vec::new();
    let mut last_manifest: Option<Value> = None;
    let mut last_html: Option<String> = None;
    let loop_max = max_repairs + 1;
    loop {
        attempts += 1;
        let reply = match call_role(
            client,
            budget,
            "Generator",
            stage,
            prompt_version,
            &cur_prompt,
            cancel,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                if e == "已取消" {
                    return Err(e);
                }
                last_issues = vec![format!("生成调用失败：{}", e)];
                if attempts >= loop_max {
                    return Err(e);
                }
                cur_prompt = build_generate_repair_prompt(
                    direction,
                    plan,
                    unit,
                    step_id,
                    &last_issues,
                    last_html.as_deref(),
                    last_manifest.as_ref(),
                );
                *repair_base += 1;
                continue;
            }
        };
        let parsed = parse_generator_output(&reply.content);
        match parsed {
            Ok((raw_manifest, html, notes)) => {
                let manifest = normalize_manifest_for_step(
                    &raw_manifest,
                    &configured_domain_marker(plan),
                    &unit.id,
                    step_id,
                    fallback_title,
                    fallback_task,
                );
                let validation = validate_page(&manifest, &html);
                if validation.ok {
                    return Ok((manifest, html, notes, validation, attempts));
                }
                last_issues = validation.issues.clone();
                last_manifest = Some(manifest);
                last_html = Some(html);
                if attempts >= loop_max {
                    return Ok((
                        last_manifest.unwrap(),
                        last_html.unwrap(),
                        notes,
                        validation,
                        attempts,
                    ));
                }
                *repair_base += 1;
                cur_prompt = build_generate_repair_prompt(
                    direction,
                    plan,
                    unit,
                    step_id,
                    &last_issues,
                    last_html.as_deref(),
                    last_manifest.as_ref(),
                );
            }
            Err(e) => {
                last_issues = vec![format!("输出格式错误：{}", e)];
                if attempts >= loop_max {
                    return Err(e);
                }
                *repair_base += 1;
                cur_prompt = build_generate_repair_prompt(
                    direction,
                    plan,
                    unit,
                    step_id,
                    &last_issues,
                    last_html.as_deref(),
                    last_manifest.as_ref(),
                );
            }
        }
    }
}

pub async fn run_generate_candidate(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    decision: &NextStepDecision,
    learner: &LearnerState,
    step_id: &str,
    step_number: u32,
    cancel: &CancelToken,
) -> Result<GenerateOutcome, String> {
    let prompt = build_generate_prompt(direction, plan, unit, decision, learner, step_id, step_number);
    let mut repair_base = 0u32;
    let fallback_title = format!("{} · 互动练习", unit.title);
    let fallback_task = if unit.what.trim().is_empty() {
        format!("完成「{}」的一道练习", unit.title)
    } else {
        unit.what.clone()
    };
    let res = generate_once_validated(
        client,
        budget,
        prompt,
        "generate_step",
        PROMPT_VERSION_GENERATE,
        direction,
        plan,
        unit,
        step_id,
        &fallback_title,
        &fallback_task,
        cancel,
        MAX_VALIDATION_REPAIRS,
        &mut repair_base,
    )
    .await;
    match res {
        Ok((manifest, html, notes, validation, attempts)) => {
            if validation.ok {
                let mut manifest = manifest;
                if let Some(ad) = decision.adaptation.as_object() {
                    if !ad.is_empty() {
                        manifest["adaptation"] = decision.adaptation.clone();
                    }
                }
                let title = as_string(manifest.get("title"));
                let task = as_string(manifest.get("task"));
                let cand = AgentCandidate {
                    schema_version: AGENT_CANDIDATE_SCHEMA.into(),
                    direction: direction.to_string(),
                    plan_version: plan.version,
                    unit_id: unit.id.clone(),
                    step_id: step_id.to_string(),
                    title: if title.is_empty() { fallback_title } else { title },
                    goal: if decision.goal.trim().is_empty() { unit.what.clone() } else { decision.goal.clone() },
                    task: if task.is_empty() { fallback_task } else { task },
                    manifest,
                    page_html: html,
                    notes,
                    validation,
                    generator_attempts: attempts,
                    validation_repairs: repair_base,
                    review_round: 0,
                    total_revisions: 0,
                    layout_repairs: 0,
                    local_revision: false,
                    degraded: false,
                    fallback_reason: String::new(),
                    adaptation: if decision.adaptation.is_null() { None } else { Some(decision.adaptation.clone()) },
                    created_at: now(),
                };
                Ok(GenerateOutcome {
                    candidate: cand,
                    usages: budget.usages.clone(),
                    fallback: false,
                })
            } else {
                // Validation repair exhausted -> safe fallback page (not blank).
                let reason = format!("页面静态校验未通过：{}", validation.issues.join("；"));
                let mut cand = fallback_candidate(
                    direction,
                    plan.version,
                    unit,
                    step_id,
                    &decision.goal,
                    &reason,
                );
                cand.manifest["domain"] = json!(configured_domain_marker(plan));
                if let Some(ad) = decision.adaptation.as_object() {
                    if !ad.is_empty() {
                        cand.manifest["adaptation"] = decision.adaptation.clone();
                        cand.adaptation = Some(decision.adaptation.clone());
                    }
                }
                cand.generator_attempts = attempts;
                cand.validation_repairs = repair_base;
                cand.validation = validate_page(&cand.manifest, &cand.page_html);
                Ok(GenerateOutcome {
                    candidate: cand,
                    usages: budget.usages.clone(),
                    fallback: true,
                })
            }
        }
        Err(e) => {
            if e == "已取消" {
                return Err(e);
            }
            let reason = format!("模型生成失败：{}", e);
            let mut cand = fallback_candidate(direction, plan.version, unit, step_id, &decision.goal, &reason);
            cand.manifest["domain"] = json!(configured_domain_marker(plan));
            if let Some(ad) = decision.adaptation.as_object() {
                if !ad.is_empty() {
                    cand.manifest["adaptation"] = decision.adaptation.clone();
                    cand.adaptation = Some(decision.adaptation.clone());
                }
            }
            cand.validation = validate_page(&cand.manifest, &cand.page_html);
            Ok(GenerateOutcome {
                candidate: cand,
                usages: budget.usages.clone(),
                fallback: true,
            })
        }
    }
}

// ---------------------------------------------------------------- reviewer orchestration

fn reviewer_input_prompt(
    plan: &LearnPlan,
    unit: &PlanUnit,
    step_id: &str,
    goal: &str,
    candidate: &AgentCandidate,
    audit: &Value,
    probe: &Value,
    render: &RenderCheckReport,
) -> String {
    // Reviewer sees ONLY: goal, unit acceptance, manifest, rendered DOM audit/probe,
    // page HTML. Never Generator notes or reasoning.
    let manifest_str = cap_chars(&candidate.manifest.to_string(), 9000);
    let page_str = cap_chars(&candidate.page_html, MAX_REVIEW_PAGE_CHARS);
    let audit_str = cap_chars(&audit.to_string(), 9000);
    let probe_str = cap_chars(&probe.to_string(), 4000);
    format!(
        r##"{system}

## 待审页面（独立审校）
方向/领域：{domain}；计划版本：v{plan_version}；unit_id：{unit_id}；step_id：{step_id}
单元：{unit_title}；步骤目标：{goal}
单元要教可练：{unit_what}
验收标准：{acceptance}
manifest：
{manifest}

## 真实渲染 DOM 审计（宿主在沙箱 iframe 中采集；不含 Generator 自述）
{audit}

## 布局/渲染探针摘要
{probe}
渲染检查 hard issues：{hard}
渲染检查 warnings：{warnings}
首屏检查：{first_screen}

## 页面 HTML（由宿主注入 tokens/bridge/probe 之前的内容，供核对逻辑/答案键；以真实渲染为准）
{page}

请独立重算核验并只输出 JSON verdict（pass/issues/checked）。critical/major issue 必须 pass=false；若首屏主练习不可见、多题只提交一题、答案键与页面逻辑矛盾、答案泄露、图示/计算/领域规则错误，必须判 fail。"##,
        system = reviewer_system_prompt(),
        domain = configured_domain_marker(plan),
        plan_version = plan.version,
        unit_id = unit.id,
        step_id = step_id,
        unit_title = unit.title,
        goal = if goal.trim().is_empty() { unit.what.as_str() } else { goal },
        unit_what = if unit.what.is_empty() { unit.title.as_str() } else { unit.what.as_str() },
        acceptance = serde_json::to_string(&unit.acceptance_criteria).unwrap_or_else(|_| "[]".into()),
        manifest = manifest_str,
        audit = audit_str,
        probe = probe_str,
        hard = serde_json::to_string(&render.hard).unwrap_or_else(|_| "[]".into()),
        warnings = serde_json::to_string(&render.warnings).unwrap_or_else(|_| "[]".into()),
        first_screen = render.first_screen,
        page = page_str
    )
}

pub struct ReviewStepOutcome {
    /// "ready" (passed or degraded fallback finalized) or "needs_audit" (candidate revised/needs re-render)
    pub status: String,
    pub candidate: AgentCandidate,
    pub pending: Option<AgentPending>,
    pub reviewer_called: bool,
    pub review_round: u32,
    pub issues_count: usize,
    pub degraded: bool,
    pub summary: String,
}

fn collect_issue_strings(v: &ReviewerVerdict) -> Vec<String> {
    v.issues
        .iter()
        .map(|i| {
            let mut s = format!("[{}] {}", i.severity, i.category);
            if !i.location.is_empty() {
                s.push_str(&format!(" @ {}", i.location));
            }
            if !i.description.is_empty() {
                s.push_str(&format!("：{}", i.description));
            }
            if !i.evidence.is_empty() {
                s.push_str(&format!(" 证据：{}", cap_chars(&i.evidence, 200)));
            }
            if !i.suggestion.is_empty() {
                s.push_str(&format!(" 建议：{}", cap_chars(&i.suggestion, 200)));
            }
            s
        })
        .collect()
}

fn finalize_pending_from_candidate(
    direction: &str,
    candidate: &AgentCandidate,
    audit: &Value,
    probe: &Value,
    render: &RenderCheckReport,
    session: &mut AgentSession,
) -> Result<AgentPending, String> {
    let existing = load_pending(direction);
    let pending = AgentPending {
        schema_version: AGENT_PENDING_SCHEMA.into(),
        direction: direction.to_string(),
        plan_version: candidate.plan_version,
        unit_id: candidate.unit_id.clone(),
        unit_index: session.current_unit_index,
        step_id: candidate.step_id.clone(),
        title: candidate.title.clone(),
        goal: candidate.goal.clone(),
        task: candidate.task.clone(),
        manifest: candidate.manifest.clone(),
        page_html: candidate.page_html.clone(),
        notes: candidate.notes.clone(),
        page_context: json!({
            "audit": audit,
            "probe": probe,
            "render": render,
            "validation": candidate.validation,
        }),
        layout_warnings: render.warnings.clone(),
        degraded: candidate.degraded,
        fallback_reason: candidate.fallback_reason.clone(),
        hints_used: existing.as_ref().map(|p| p.hints_used).unwrap_or(0),
        hints_revealed: existing.as_ref().map(|p| p.hints_revealed).unwrap_or(0),
        revision_count: candidate.review_round,
        local_revision_count: existing.as_ref().map(|p| p.local_revision_count).unwrap_or(0),
        layout_repair_count: candidate.layout_repairs,
        attempts_count: existing.as_ref().map(|p| p.attempts_count).unwrap_or(0),
        last_feedback: existing.as_ref().and_then(|p| p.last_feedback.clone()),
        last_review: existing.as_ref().map(|p| p.last_review.clone()).unwrap_or_default(),
        created_at: existing
            .as_ref()
            .map(|p| p.created_at.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(now),
        updated_at: now(),
    };
    // Reset per-step attempt counters when the step_id changed.
    let pending = match existing {
        Some(prev) if prev.step_id != pending.step_id => {
            let mut p = pending;
            p.attempts_count = 0;
            p.last_feedback = None;
            p.hints_used = 0;
            p.hints_revealed = 0;
            p.updated_at = now();
            p
        }
        _ => pending,
    };
    save_pending(&pending)?;
    if candidate.local_revision {
        session.local_revision_count = pending.local_revision_count;
    }
    session.current_unit_id = candidate.unit_id.clone();
    session.current_step_id = candidate.step_id.clone();
    session.learner.hints_used = pending.hints_used;
    session.learner.hints_total = hints_from_manifest(&pending.manifest).len() as u32;
    session.learner.last_step_id = pending.step_id.clone();
    if let Some(idx) = plan_unit_index_for_step(session, &candidate.manifest, &candidate.unit_id) {
        session.current_unit_index = Some(idx);
    }
    session.phase = "learning".into();
    if candidate.degraded {
        session.fallback_count = session.fallback_count.saturating_add(1);
    }
    clear_candidate(direction);
    Ok(pending)
}

fn plan_unit_index_for_step(session: &AgentSession, manifest: &Value, unit_id: &str) -> Option<usize> {
    let _ = manifest;
    let version = session.confirmed_version.or(session.plan_version)?;
    let plan = load_plan_version(&session.direction, version)?;
    plan.unit_index(unit_id)
}

pub fn hints_from_manifest(manifest: &Value) -> Vec<String> {
    manifest
        .get("hints")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// One Reviewer round for the current staged candidate, using real rendered audit/probe.
/// If Reviewer rejects and revision budget remains, Generator revises from structured issues
/// only and a new candidate is returned with status "needs_audit" (frontend re-renders and
/// re-audits). If cap reached, finalizes a safe degraded fallback page (never shows bad page).
pub async fn run_review_round(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    mut session: AgentSession,
    mut candidate: AgentCandidate,
    audit: &Value,
    probe: &Value,
    ready: bool,
    load_error: &str,
    cancel: &CancelToken,
) -> Result<ReviewStepOutcome, String> {
    let render = evaluate_render_checks(probe, audit, ready, load_error);
    // If page failed to load/render at all, do not spend a Reviewer call on garbage:
    // feed render/load issues to Generator repair (bounded), then fallback if cap reached.
    if !ready || !load_error.trim().is_empty() {
        let issues = if render.hard.is_empty() {
            vec!["页面未就绪或加载失败，请检查首屏结构、桥接 ready 调用与脚本错误。".to_string()]
        } else {
            render.hard.clone()
        };
        return revise_or_fallback(
            client,
            budget,
            direction,
            plan,
            unit,
            &mut session,
            &mut candidate,
            audit,
            probe,
            &render,
            issues,
            "render_failed",
            false,
            cancel,
        )
        .await;
    }
    // Safe degraded fallback pages (built deterministically) are already labelled; still
    // require that the host rendered them successfully, but do not waste a Reviewer call.
    if candidate.degraded {
        if !render.ok {
            let reason = format!(
                "安全降级页面渲染检查未通过（{}）",
                cap_chars(&render.hard.join("；"), 160)
            );
            return finish_fallback(
                direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget,
            );
        }
        let pending = finalize_pending_from_candidate(
            direction, &candidate, audit, probe, &render, &mut session,
        )?;
        record_budget(&mut session, budget);
        save_session(&session)?;
        let rr = candidate.review_round;
        return Ok(ReviewStepOutcome {
            status: "ready".into(),
            candidate,
            pending: Some(pending),
            reviewer_called: false,
            review_round: rr,
            issues_count: 0,
            degraded: true,
            summary: "安全降级页面已通过基础渲染检查（未调用 Reviewer）".into(),
        });
    }
    let stage = format!("step{}_review{}", session.step_seq, candidate.review_round + 1);
    let prompt = reviewer_input_prompt(
        plan,
        unit,
        &candidate.step_id,
        &candidate.goal,
        &candidate,
        audit,
        probe,
        &render,
    );
    let reply = call_role(
        client,
        budget,
        "Reviewer",
        &stage,
        PROMPT_VERSION_REVIEWER,
        &prompt,
        cancel,
    )
    .await;
    let reply = match reply {
        Ok(r) => r,
        Err(e) => {
            if e == "已取消" {
                return Err(e);
            }
            // Timeout/other error: degrade safely rather than showing unreviewed page.
            let reason = format!("专家审校调用失败（{}），已使用安全降级页面", e);
            return finish_fallback(
                direction,
                plan,
                unit,
                &mut session,
                &mut candidate,
                audit,
                probe,
                &render,
                &reason,
                budget,
            );
        }
    };
    let mut verdict = match parse_reviewer_output(&reply.content) {
        Ok(v) => v,
        Err(first_err) => {
            // One bounded parse retry with a stricter concise-JSON instruction (no semantic change).
            let retry_prompt = format!(
                "{}\n\n## 重要：上一次输出无法解析为 JSON（{}）。请只输出一个更精简的合法 JSON 对象：不要 markdown/注释，字符串内不要换行，issues 最多 6 条，description/evidence/suggestion 各 <= 100 字。",
                prompt, first_err
            );
            let retry_stage = format!("{}_parse_retry", stage);
            match call_role(
                client,
                budget,
                "Reviewer",
                &retry_stage,
                PROMPT_VERSION_REVIEWER,
                &retry_prompt,
                cancel,
            )
            .await
            {
                Ok(r2) => match parse_reviewer_output(&r2.content) {
                    Ok(v) => v,
                    Err(e2) => {
                        let reason = format!("专家审校输出无法解析（{}），已使用安全降级页面", e2);
                        return finish_fallback(
                            direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget,
                        );
                    }
                },
                Err(e2) => {
                    if e2 == "已取消" {
                        return Err(e2);
                    }
                    let reason = format!("专家审校重试调用失败（{}），已使用安全降级页面", e2);
                    return finish_fallback(
                        direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget,
                    );
                }
            }
        }
    };
    candidate.review_round += 1;
    session.last_review_summary = verdict.summary.clone();
    let pass = verdict.gate_pass();
    if pass {
        let pending = finalize_pending_from_candidate(
            direction,
            &candidate,
            audit,
            probe,
            &render,
            &mut session,
        )?;
        record_budget(&mut session, budget);
        save_session(&session)?;
        let degraded_out = candidate.degraded;
        let rr = candidate.review_round;
        return Ok(ReviewStepOutcome {
            status: "ready".into(),
            candidate,
            pending: Some(pending),
            reviewer_called: true,
            review_round: rr,
            issues_count: verdict.issues.len(),
            degraded: degraded_out,
            summary: verdict.summary.clone(),
        });
    }
    let blocking: Vec<String> = verdict
        .blocking_issues()
        .into_iter()
        .map(|i| {
            let mut s = format!("[{}] {}", i.severity, i.category);
            if !i.location.is_empty() {
                s.push_str(&format!(" @ {}", i.location));
            }
            if !i.description.is_empty() {
                s.push_str(&format!("：{}", i.description));
            }
            if !i.suggestion.is_empty() {
                s.push_str(&format!(" 建议：{}", cap_chars(&i.suggestion, 200)));
            }
            s
        })
        .collect();
    let issues = if blocking.is_empty() {
        collect_issue_strings(&verdict)
    } else {
        blocking
    };
    if candidate.review_round >= MAX_REVIEW_ROUNDS {
        let reason = format!(
            "专家审校 {} 轮仍未通过（{}），已降级为安全教学卡",
            candidate.review_round,
            cap_chars(&verdict.summary, 120)
        );
        return finish_fallback(
            direction,
            plan,
            unit,
            &mut session,
            &mut candidate,
            audit,
            probe,
            &render,
            &reason,
            budget,
        );
    }
    revise_or_fallback(
        client,
        budget,
        direction,
        plan,
        unit,
        &mut session,
        &mut candidate,
        audit,
        probe,
        &render,
        issues,
        "review_rejected",
        true,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn revise_or_fallback(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    session: &mut AgentSession,
    candidate: &mut AgentCandidate,
    audit: &Value,
    probe: &Value,
    render: &RenderCheckReport,
    issues: Vec<String>,
    stage: &str,
    count_review_round: bool,
    cancel: &CancelToken,
) -> Result<ReviewStepOutcome, String> {
    let revisions_used = candidate.total_revisions;
    let exhausted = revisions_used >= MAX_GENERATOR_REVISIONS
        || (count_review_round && candidate.review_round >= MAX_REVIEW_ROUNDS);
    if exhausted {
        let reason = format!(
            "页面修订达到上限（{} 条问题未修复），已降级为安全教学卡",
            issues.len()
        );
        return finish_fallback(
            direction,
            plan,
            unit,
            session,
            candidate,
            audit,
            probe,
            render,
            &reason,
            budget,
        );
    }
    if count_review_round && candidate.review_round == 0 {
        candidate.review_round = 1;
    }
    let prompt = build_generate_repair_prompt(
        direction,
        plan,
        unit,
        &candidate.step_id,
        &issues,
        Some(&candidate.page_html),
        Some(&candidate.manifest),
    );
    let mut repair_base = 0u32;
    let res = generate_once_validated(
        client,
        budget,
        prompt,
        stage,
        if stage == "render_failed" {
            PROMPT_VERSION_REPAIR
        } else {
            PROMPT_VERSION_REVISE
        },
        direction,
        plan,
        unit,
        &candidate.step_id,
        &candidate.title,
        &candidate.task,
        cancel,
        if stage == "render_failed" { 1 } else { 0 },
        &mut repair_base,
    )
    .await;
    match res {
        Ok((manifest, html, notes, validation, _attempts)) => {
            if validation.ok {
                candidate.manifest = manifest;
                candidate.page_html = html;
                candidate.notes = notes;
                candidate.validation = validation;
                candidate.total_revisions += 1;
                if stage == "render_failed" {
                    candidate.layout_repairs += 1;
                }
                candidate.title = {
                    let t = as_string(candidate.manifest.get("title"));
                    if t.is_empty() { candidate.title.clone() } else { t }
                };
                candidate.task = {
                    let t = as_string(candidate.manifest.get("task"));
                    if t.is_empty() { candidate.task.clone() } else { t }
                };
                candidate.created_at = now();
                save_candidate(candidate)?;
                record_budget(session, budget);
                save_session(session)?;
                Ok(ReviewStepOutcome {
                    status: "needs_audit".into(),
                    candidate: candidate.clone(),
                    pending: None,
                    reviewer_called: stage != "render_failed",
                    review_round: candidate.review_round,
                    issues_count: issues.len(),
                    degraded: false,
                    summary: if stage == "render_failed" {
                        format!("版式/加载问题，正在自动修订（第 {} 轮）", candidate.total_revisions)
                    } else {
                        format!("专家提出 {} 条修改意见，正在修订（第 {} 轮）", issues.len(), candidate.total_revisions)
                    },
                })
            } else {
                let reason = format!(
                    "自动修订后仍未通过静态校验（{}），已降级为安全教学卡",
                    cap_chars(&validation.issues.join("；"), 160)
                );
                finish_fallback(
                    direction, plan, unit, session, candidate, audit, probe, render, &reason, budget,
                )
            }
        }
        Err(e) => {
            if e == "已取消" {
                return Err(e);
            }
            let reason = format!("自动修订调用失败（{}），已降级为安全教学卡", e);
            finish_fallback(
                direction, plan, unit, session, candidate, audit, probe, render, &reason, budget,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_fallback(
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    session: &mut AgentSession,
    candidate: &mut AgentCandidate,
    audit: &Value,
    probe: &Value,
    render: &RenderCheckReport,
    reason: &str,
    budget: &AgentBudget,
) -> Result<ReviewStepOutcome, String> {
    record_budget(session, budget);
    let mut fb = fallback_candidate(
        direction,
        plan.version,
        unit,
        &candidate.step_id,
        &candidate.goal,
        reason,
    );
    fb.manifest["domain"] = json!(configured_domain_marker(plan));
    fb.validation = validate_page(&fb.manifest, &fb.page_html);
    fb.generator_attempts = candidate.generator_attempts;
    fb.review_round = candidate.review_round;
    fb.total_revisions = candidate.total_revisions;
    if let Some(ad) = candidate.adaptation.clone() {
        if ad.is_object() && !ad.as_object().map(|o| o.is_empty()).unwrap_or(true) {
            fb.manifest["adaptation"] = ad.clone();
            fb.adaptation = Some(ad);
        }
    }
    let pending = finalize_pending_from_candidate(direction, &fb, audit, probe, render, session)?;
    save_session(session)?;
    Ok(ReviewStepOutcome {
        status: "ready".into(),
        candidate: fb.clone(),
        pending: Some(pending),
        reviewer_called: candidate.review_round > 0,
        review_round: candidate.review_round,
        issues_count: 0,
        degraded: true,
        summary: reason.to_string(),
    })
}

/// Layout/repair round triggered by host render probe after a page is audited.
pub async fn run_layout_repair_round(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    mut session: AgentSession,
    mut candidate: AgentCandidate,
    issues: Vec<String>,
    warnings: Vec<String>,
    audit: &Value,
    probe: &Value,
    cancel: &CancelToken,
) -> Result<ReviewStepOutcome, String> {
    if candidate.layout_repairs >= MAX_LAYOUT_REPAIRS {
        let render = evaluate_render_checks(probe, audit, true, "");
        let reason = format!(
            "版式自动修复达到上限（{} 处：{}），已降级为安全教学卡",
            issues.len(),
            cap_chars(&issues.join("；"), 140)
        );
        return finish_fallback(direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget);
    }
    let mut all_issues = issues;
    if !warnings.is_empty() {
        all_issues.push(format!("渲染警告（请一并修复）：{}", warnings.join("；")));
    }
    let prompt = build_generate_repair_prompt(
        direction,
        plan,
        unit,
        &candidate.step_id,
        &all_issues,
        Some(&candidate.page_html),
        Some(&candidate.manifest),
    );
    let mut repair_base = 0u32;
    let res = generate_once_validated(
        client,
        budget,
        prompt,
        "layout_repair",
        PROMPT_VERSION_REPAIR,
        direction,
        plan,
        unit,
        &candidate.step_id,
        &candidate.title,
        &candidate.task,
        cancel,
        1,
        &mut repair_base,
    )
    .await;
    match res {
        Ok((manifest, html, notes, validation, _attempts)) => {
            if validation.ok {
                candidate.manifest = manifest;
                candidate.page_html = html;
                candidate.notes = notes;
                candidate.validation = validation;
                candidate.layout_repairs += 1;
                candidate.title = {
                    let t = as_string(candidate.manifest.get("title"));
                    if t.is_empty() { candidate.title.clone() } else { t }
                };
                candidate.task = {
                    let t = as_string(candidate.manifest.get("task"));
                    if t.is_empty() { candidate.task.clone() } else { t }
                };
                candidate.created_at = now();
                save_candidate(&candidate)?;
                session.layout_repair_count = session.layout_repair_count.saturating_add(1);
                record_budget(&mut session, budget);
                save_session(&session)?;
                let rr = candidate.review_round;
                let lr = candidate.layout_repairs;
                Ok(ReviewStepOutcome {
                    status: "needs_audit".into(),
                    candidate,
                    pending: None,
                    reviewer_called: false,
                    review_round: rr,
                    issues_count: all_issues.len(),
                    degraded: false,
                    summary: format!("版式修复完成（第 {} 轮），重新渲染检查", lr),
                })
            } else {
                let render = evaluate_render_checks(probe, audit, true, "");
                let reason = format!("版式修复后仍未通过静态校验，已降级为安全教学卡");
                finish_fallback(direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget)
            }
        }
        Err(e) => {
            if e == "已取消" {
                return Err(e);
            }
            let render = evaluate_render_checks(probe, audit, true, "");
            let reason = format!("版式修复调用失败（{}），已降级为安全教学卡", e);
            finish_fallback(direction, plan, unit, &mut session, &mut candidate, audit, probe, &render, &reason, budget)
        }
    }
}

// ---------------------------------------------------------------- local page revision (learner feedback)

#[derive(Debug)]
pub struct LocalRevisionOutcome {
    pub candidate: AgentCandidate,
    pub intent: String,
    pub guidance: String,
    pub ack: String,
    pub updated_preferences: Vec<String>,
}

pub async fn run_local_revision(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    plan: &LearnPlan,
    unit: &PlanUnit,
    pending: &AgentPending,
    feedback_text: &str,
    cancel: &CancelToken,
    used_local_revisions: u32,
) -> Result<LocalRevisionOutcome, String> {
    if used_local_revisions >= MAX_LOCAL_REVISIONS {
        return Err("本步骤的页内反馈修订次数已用完（上限 2 次），可继续作答或进入下一步。".into());
    }
    // Conductor interprets feedback intent and writes guidance (fresh context).
    let cprompt = conductor_feedback_prompt(pending, feedback_text);
    let mut intent = "other".to_string();
    let mut guidance = "做局部调整：换一个更易懂的例子，保留原交互与判分。".to_string();
    let mut ack = "已收到你的反馈，老师会据此调整本页。".to_string();
    let mut prefs: Vec<String> = Vec::new();
    match call_role(
        client,
        budget,
        "Conductor",
        "page_feedback",
        PROMPT_VERSION_FEEDBACK,
        &cprompt,
        cancel,
    )
    .await
    {
        Ok(r) => {
            if let Ok(v) = extract_json_object(&r.content) {
                let i = as_string(v.get("intent"));
                if !i.is_empty() {
                    intent = i;
                }
                let g = as_string(v.get("guidance_for_generator"));
                if !g.is_empty() {
                    guidance = g;
                }
                let a = as_string(v.get("ack_to_learner"));
                if !a.is_empty() {
                    ack = a;
                }
                prefs = as_string_vec(v.get("updated_preferences"));
            }
        }
        Err(e) if e == "已取消" => return Err(e),
        Err(_) => {
            // Keep deterministic guidance; Generator revision still runs.
        }
    }
    let gprompt = build_local_revision_prompt(direction, plan, pending, &guidance, feedback_text);
    let mut repair_base = 0u32;
    let res = generate_once_validated(
        client,
        budget,
        gprompt,
        "local_revision",
        PROMPT_VERSION_REVISE,
        direction,
        plan,
        unit,
        &pending.step_id,
        &pending.title,
        &pending.task,
        cancel,
        1,
        &mut repair_base,
    )
    .await;
    match res {
        Ok((manifest, html, notes, validation, attempts)) => {
            if !validation.ok {
                return Err(format!(
                    "局部修订未通过静态校验：{}",
                    cap_chars(&validation.issues.join("；"), 160)
                ));
            }
            let title = as_string(manifest.get("title"));
            let task = as_string(manifest.get("task"));
            let cand = AgentCandidate {
                schema_version: AGENT_CANDIDATE_SCHEMA.into(),
                direction: direction.to_string(),
                plan_version: pending.plan_version,
                unit_id: pending.unit_id.clone(),
                step_id: pending.step_id.clone(),
                title: if title.is_empty() { pending.title.clone() } else { title },
                goal: pending.goal.clone(),
                task: if task.is_empty() { pending.task.clone() } else { task },
                manifest,
                page_html: html,
                notes,
                validation,
                generator_attempts: attempts,
                validation_repairs: repair_base,
                review_round: 0,
                total_revisions: 0,
                layout_repairs: 0,
                local_revision: true,
                degraded: false,
                fallback_reason: String::new(),
                adaptation: pending.manifest.get("adaptation").cloned(),
                created_at: now(),
            };
            save_candidate(&cand)?;
            Ok(LocalRevisionOutcome {
                candidate: cand,
                intent,
                guidance,
                ack,
                updated_preferences: prefs,
            })
        }
        Err(e) => {
            if e == "已取消" {
                Err(e)
            } else {
                Err(format!("局部修订生成失败：{}", e))
            }
        }
    }
}

// ---------------------------------------------------------------- grader orchestration

fn payload_to_string(payload: &Value) -> String {
    let raw = match payload {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    cap_chars(&raw, 500)
}

fn grader_prompt(pending: &AgentPending, learner: &LearnerState, payload: &Value, hints_used: u32, attempt_index: u32) -> String {
    let manifest_str = cap_chars(&pending.manifest.to_string(), 9000);
    let ctx = pending.page_context.get("audit").cloned().unwrap_or(Value::Null);
    let visible = ctx
        .get("visible_text")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let controls = ctx.get("controls").cloned().unwrap_or(Value::Null);
    let svg = ctx.get("svg_summary").cloned().unwrap_or(Value::Null);
    let prev_attempts: Vec<Value> = learner
        .attempts
        .iter()
        .rev()
        .take(4)
        .map(|a| json!({"attempt_index": a.attempt_index, "payload": a.payload, "verdict": a.verdict, "feedback": a.feedback, "error_attribution": a.error_attribution}))
        .collect();
    format!(
        r##"{system}

## 判分上下文（独立 Grader）
步骤目标：{goal}
单元：{unit_id}；步骤：{step_id}
题目（学生可见任务）：{task}
manifest（含 verifier/tasks/answer_key/rubric/hints）：
{manifest}

页面可见文本（渲染后采集，截断）：
{visible}

页面控件摘要：{controls}
图示摘要：{svg}
本次提交 payload（学习者实际提交，原样；可能是单题 {{type,value}} 或多题 multi answers）：
{payload}
本次 attempt_index：{attempt_index}；已使用提示：{hints} 级
之前提交（供反馈对比，可选）：{prev}

请独立核对答案并只输出 JSON verdict。多题必须逐项核对所有子题；payload 原样保留不要改写。"##,
        system = grader_system_prompt(),
        goal = pending.goal,
        unit_id = pending.unit_id,
        step_id = pending.step_id,
        task = pending.task,
        manifest = manifest_str,
        visible = cap_chars(visible, 5000),
        controls = cap_chars(&controls.to_string(), 3000),
        svg = cap_chars(&svg.to_string(), 3000),
        payload = serde_json::to_string(payload).unwrap_or_else(|_| payload.to_string()),
        attempt_index = attempt_index,
        hints = hints_used,
        prev = serde_json::to_string(&prev_attempts).unwrap_or_else(|_| "[]".into())
    )
}

pub struct GradeOutcome {
    pub attempt: AgentAttempt,
    pub verdict: GraderVerdict,
    pub pending: AgentPending,
    pub session: AgentSession,
    pub map_item_index: Option<usize>,
}

/// Record a graded attempt into session/attempts.jsonl/pending and readable md log.
#[allow(clippy::too_many_arguments)]
fn record_graded_attempt(
    direction: &str,
    pending: &mut AgentPending,
    session: &mut AgentSession,
    verdict: &GraderVerdict,
    payload: &Value,
    hints_used: u32,
    attempt_index: u32,
) -> Result<(AgentAttempt, Option<usize>), String> {
    let attempt_id = format!("{}-a{}", pending.step_id, attempt_index);
    let pass = verdict.verdict == "pass" || verdict.correct;
    let mut v = verdict.clone();
    if pass {
        v.verdict = "pass".into();
        v.correct = true;
        v.error_attribution = "none".into();
        v.error_attribution_zh = attribution_zh("none");
    } else if v.verdict != "partial" && v.verdict != "retry" {
        v.verdict = "retry".into();
    }
    let attempt = AgentAttempt {
        attempt_id: attempt_id.clone(),
        ts: now(),
        step_id: pending.step_id.clone(),
        unit_id: pending.unit_id.clone(),
        task: pending.task.clone(),
        payload: payload.clone(), // raw structured payload preserved exactly
        verdict: v.verdict.clone(),
        correct: pass,
        score: v.score,
        feedback: v.feedback.clone(),
        error_attribution: v.error_attribution.clone(),
        error_attribution_zh: v.error_attribution_zh.clone(),
        next_step: v.next_step.clone(),
        hints_used,
        attempt_index,
        source: "agent-grader".into(),
        rendered_in_page: false,
        feedback_render_mode: String::new(),
    };
    // Readable md log (old parser compatible; new optional 步骤/单元 lines).
    let log = state::parse_log(direction);
    let item_idx = log
        .items
        .iter()
        .position(|i| i.text == pending.title || i.text.contains(&pending.title))
        .or_else(|| pending.unit_index)
        .or(session.current_unit_index);
    let item_text = item_idx
        .and_then(|i| log.items.get(i))
        .map(|i| i.text.clone())
        .unwrap_or_else(|| pending.title.clone());
    let hints_vec: Vec<String> = hints_from_manifest(&pending.manifest);
    let hint_entries: Vec<state::RoundHint> = hints_vec
        .iter()
        .take(hints_used as usize)
        .enumerate()
        .map(|(i, t)| state::RoundHint {
            level: (i + 1) as u32,
            text: t.clone(),
            source: "model".into(),
        })
        .collect();
    let attr = if pass {
        state::RoundAttribution {
            status: "structured".into(),
            error_point: String::new(),
            misconception: String::new(),
            next_focus: v.next_step.clone(),
        }
    } else {
        state::RoundAttribution {
            status: "structured".into(),
            error_point: cap_chars(&v.feedback, 120),
            misconception: if v.error_attribution_zh.is_empty() {
                "其他错误".into()
            } else {
                v.error_attribution_zh.clone()
            },
            next_focus: v.next_step.clone(),
        }
    };
    let meta = state::RoundMeta {
        item_index: item_idx,
        item_text,
        round_kind: String::new(),
        variant: String::new(),
        variant_prompt: String::new(),
        control_summary: format!("agent-page；{}", if pass { "过" } else { "再练" }),
        policy_version: "agent-v1".into(),
        hint_budget: hints_vec.len() as u32,
        step_id: pending.step_id.clone(),
        unit_id: pending.unit_id.clone(),
    };
    let verdict_text = match v.verdict.as_str() {
        "pass" => "过（Agent Grader）",
        "partial" => "部分正确（Agent Grader）",
        _ => "再练（Agent Grader）",
    };
    state::append_round_with_meta(
        direction,
        &pending.task,
        &payload_to_string(payload),
        &v.feedback,
        verdict_text,
        "agent-grader",
        &hint_entries,
        Some(&attr),
        &meta,
    )?;
    // Update map item progress: pass -> [x], wrong -> [·] (keep [x] if already passed).
    if let Some(idx) = item_idx {
        if pass {
            state::mark_item(direction, idx, true);
            if !session.learner.passed_units.contains(&pending.unit_id) {
                session.learner.passed_units.push(pending.unit_id.clone());
            }
        } else {
            let cur_state = state::parse_log(direction)
                .items
                .get(idx)
                .map(|i| i.state.clone())
                .unwrap_or_default();
            if cur_state != "x" {
                state::mark_item(direction, idx, false);
            }
        }
    }
    // Persist learner state + JSONL attempt ledger.
    session.learner.attempts.push(attempt.clone());
    if pass {
        session.learner.last_error_attribution = "none".into();
        session.learner.last_error_attribution_zh = attribution_zh("none");
    } else {
        session.learner.wrong_payloads.push(payload.clone());
        session.learner.last_error_attribution = v.error_attribution.clone();
        session.learner.last_error_attribution_zh = v.error_attribution_zh.clone();
    }
    session.learner.last_feedback = v.feedback.clone();
    session.learner.next_focus = v.next_step.clone();
    session.learner.last_step_id = pending.step_id.clone();
    append_attempt_line(direction, &attempt);
    // Update pending snapshot.
    pending.attempts_count = attempt_index;
    pending.hints_used = pending.hints_used.max(hints_used);
    pending.last_feedback = Some(json!({
        "attempt_id": attempt_id,
        "attempt_index": attempt_index,
        "verdict": v.verdict,
        "correct": pass,
        "score": v.score,
        "feedback": v.feedback,
        "error_attribution": v.error_attribution,
        "error_attribution_zh": v.error_attribution_zh,
        "next_step": v.next_step,
    }));
    pending.updated_at = now();
    save_pending(pending)?;
    Ok((attempt, item_idx))
}

pub async fn run_grader(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    pending: &mut AgentPending,
    session: &mut AgentSession,
    payload: &Value,
    hints_used: u32,
    cancel: &CancelToken,
) -> Result<GradeOutcome, String> {
    let attempt_index = pending.attempts_count + 1;
    let stage = format!("step{}_{}", session.step_seq, pending.step_id);
    let prompt = grader_prompt(pending, &session.learner, payload, hints_used, attempt_index);
    let reply = call_role(
        client,
        budget,
        "Grader",
        &stage,
        PROMPT_VERSION_GRADER,
        &prompt,
        cancel,
    )
    .await?;
    let verdict = parse_grader_output(&reply.content)?;
    let (attempt, item_idx) =
        record_graded_attempt(direction, pending, session, &verdict, payload, hints_used, attempt_index)?;
    let final_verdict = GraderVerdict {
        verdict: attempt.verdict.clone(),
        correct: attempt.correct,
        score: attempt.score,
        feedback: attempt.feedback.clone(),
        error_attribution: attempt.error_attribution.clone(),
        error_attribution_zh: attempt.error_attribution_zh.clone(),
        next_step: attempt.next_step.clone(),
        reasoning_summary: verdict.reasoning_summary.clone(),
    };
    record_budget(session, budget);
    save_session(session)?;
    Ok(GradeOutcome {
        attempt,
        verdict: final_verdict,
        pending: pending.clone(),
        session: session.clone(),
        map_item_index: item_idx,
    })
}

// ---------------------------------------------------------------- views builders

fn plan_payload(
    direction: &str,
    plan: &LearnPlan,
    meta: &PlanVersionMeta,
    session: &AgentSession,
    viewing_version: Option<u32>,
) -> Value {
    let versions: Vec<Value> = session
        .plan_versions
        .iter()
        .map(|v| {
            let m = load_plan_meta(direction, *v);
            json!({
                "version": v,
                "created_at": m.created_at,
                "confirmed": session.confirmed_version == Some(*v),
                "feedback": m.feedback,
                "summary": m.diff.as_ref().map(|d| d.summary.clone()).unwrap_or_default(),
                "degraded": m.degraded,
            })
        })
        .collect();
    json!({
        "plan": plan,
        "version": meta.version,
        "viewing_version": viewing_version.unwrap_or(meta.version),
        "latest_version": session.plan_version,
        "confirmed_version": session.confirmed_version,
        "confirmed": session.confirmed_version == Some(meta.version),
        "versions": versions,
        "research_md": meta.research_md,
        "negotiation_md": meta.negotiation_md,
        "reply": meta.reply,
        "feedback": meta.feedback,
        "diff": meta.diff,
        "degraded": meta.degraded,
        "sources": plan.sources,
        "goal": plan.goal,
        "domain_label": plan.domain_label,
    })
}

pub fn step_payload(
    direction: &str,
    pending: &AgentPending,
    session: &AgentSession,
    include_html: bool,
) -> Value {
    let log = state::parse_log(direction);
    let done = log.items.iter().filter(|i| i.state == "x").count();
    let total = log.items.len();
    let current_attempts: Vec<&AgentAttempt> = session
        .learner
        .attempts
        .iter()
        .filter(|a| a.step_id == pending.step_id)
        .collect();
    let last_feedback = pending.last_feedback.clone();
    let can_next = last_feedback
        .as_ref()
        .and_then(|f| f.get("verdict"))
        .and_then(|v| v.as_str())
        .map(|v| v == "pass")
        .unwrap_or(false);
    let hints = hints_from_manifest(&pending.manifest);
    let mut payload = json!({
        "direction": direction,
        "plan_version": pending.plan_version,
        "unit_id": pending.unit_id,
        "unit_index": pending.unit_index,
        "step_id": pending.step_id,
        "title": pending.title,
        "goal": pending.goal,
        "task": pending.task,
        "manifest": pending.manifest,
        "notes": pending.notes,
        "degraded": pending.degraded,
        "fallback_reason": pending.fallback_reason,
        "layout_warnings": pending.layout_warnings,
        "hints": hints,
        "hints_used": pending.hints_used,
        "hints_revealed": pending.hints_revealed,
        "attempts": current_attempts,
        "attempts_count": pending.attempts_count,
        "last_feedback": last_feedback,
        "last_review": pending.last_review,
        "can_next": can_next,
        "revision_count": pending.revision_count,
        "local_revision_count": pending.local_revision_count,
        "layout_repair_count": pending.layout_repair_count,
        "progress": {"done": done, "total": total, "items": log.items},
        "step_seq": session.step_seq,
    });
    if include_html {
        payload["page_html"] = json!(pending.page_html);
        payload["page_context"] = pending.page_context.clone();
    }
    payload
}

fn candidate_payload(candidate: &AgentCandidate, review_round: u32, session: &AgentSession) -> Value {
    json!({
        "candidate": {
            "direction": candidate.direction,
            "plan_version": candidate.plan_version,
            "unit_id": candidate.unit_id,
            "step_id": candidate.step_id,
            "title": candidate.title,
            "goal": candidate.goal,
            "task": candidate.task,
            "manifest": candidate.manifest,
            "page_html": candidate.page_html,
            "notes": candidate.notes,
            "validation": candidate.validation,
            "degraded": candidate.degraded,
            "fallback_reason": candidate.fallback_reason,
            "review_round": candidate.review_round,
            "total_revisions": candidate.total_revisions,
            "layout_repairs": candidate.layout_repairs,
            "local_revision": candidate.local_revision,
            "adaptation": candidate.adaptation,
            "generator_attempts": candidate.generator_attempts,
        },
        "review_round": review_round,
        "step_seq": session.step_seq,
        "review": {
            "round": candidate.review_round,
            "total_revisions": candidate.total_revisions,
            "summary": session.last_review_summary,
        }
    })
}

pub fn build_plan_view(direction: &str, session: &AgentSession, viewing_version: Option<u32>) -> AgentStateView {
    let version = viewing_version
        .or(session.plan_version)
        .unwrap_or(1);
    match load_plan_version(direction, version) {
        Some(plan) => {
            let meta = load_plan_meta(direction, version);
            AgentStateView {
                exists: true,
                kind: "plan".into(),
                direction: direction.to_string(),
                goal: plan.goal.clone(),
                phase: session.phase.clone(),
                payload: plan_payload(direction, &plan, &meta, session, viewing_version),
            }
        }
        None => AgentStateView::none(direction, &session.goal),
    }
}

/// Build the current persisted view (no model calls). Used by agent_state resume.
pub fn current_state_view(direction: &str) -> AgentStateView {
    let goal = state::parse_log(direction).goal;
    let sess = match load_session(direction) {
        Some(s) => s,
        None => return AgentStateView::none(direction, &goal),
    };
    if sess.confirmed_version.is_none() {
        if let Some(v) = sess.plan_version {
            if load_plan_version(direction, v).is_some() {
                return build_plan_view(direction, &sess, None);
            }
        }
        // planning interrupted before a plan existed -> recoverable planning state
        return AgentStateView {
            exists: true,
            kind: "planning".into(),
            direction: direction.to_string(),
            goal: sess.goal.clone(),
            phase: sess.phase.clone(),
            payload: json!({"recoverable": true}),
        };
    }
    if let Some(pending) = load_pending(direction) {
        // If a candidate is also staged (e.g. local revision in flight), candidate takes precedence.
        if let Some(candidate) = load_candidate(direction) {
            return AgentStateView {
                exists: true,
                kind: "needs_audit".into(),
                direction: direction.to_string(),
                goal: sess.goal.clone(),
                phase: sess.phase.clone(),
                payload: candidate_payload(&candidate, candidate.review_round, &sess),
            };
        }
        return AgentStateView {
            exists: true,
            kind: "step".into(),
            direction: direction.to_string(),
            goal: sess.goal.clone(),
            phase: sess.phase.clone(),
            payload: step_payload(direction, &pending, &sess, true),
        };
    }
    if let Some(candidate) = load_candidate(direction) {
        return AgentStateView {
            exists: true,
            kind: "needs_audit".into(),
            direction: direction.to_string(),
            goal: sess.goal.clone(),
            phase: sess.phase.clone(),
            payload: candidate_payload(&candidate, candidate.review_round, &sess),
        };
    }
    AgentStateView {
        exists: true,
        kind: "confirmed".into(),
        direction: direction.to_string(),
        goal: sess.goal.clone(),
        phase: sess.phase.clone(),
        payload: {
            let v = sess.confirmed_version.unwrap_or(1);
            match load_plan_version(direction, v) {
                Some(plan) => {
                    let meta = load_plan_meta(direction, v);
                    plan_payload(direction, &plan, &meta, &sess, None)
                }
                None => json!({}),
            }
        },
    }
}

// ---------------------------------------------------------------- hint / review helpers

#[derive(Clone, Debug, Serialize)]
pub struct AgentHintView {
    pub index: u32,
    pub text: String,
    pub total: u32,
    pub used: u32,
    pub max: u32,
    pub remaining: u32,
    pub source: String,
    pub offline: bool,
    pub label: String,
    pub prompt_version: String,
}

pub fn hint_for_pending(
    direction: &str,
    index: u32,
    session: &mut AgentSession,
    pending: &mut AgentPending,
) -> AgentHintView {
    let hints = hints_from_manifest(&pending.manifest);
    let total = hints.len() as u32;
    let max = total;
    let level = index.max(1);
    let text = if (level as usize) <= hints.len() {
        hints[(level - 1) as usize].clone()
    } else if hints.is_empty() {
        "先读题，圈出关键条件，再一步一步核对；不要急着提交。".to_string()
    } else {
        hints.last().cloned().unwrap_or_default()
    };
    let source = if pending.degraded {
        "fallback".to_string()
    } else if hints.is_empty() {
        "offline".to_string()
    } else {
        "manifest".to_string()
    };
    let offline = source == "offline";
    let label = if pending.degraded {
        "安全降级 · 通用提示（未调用模型）".to_string()
    } else if offline {
        "通用提示（未调用模型）".to_string()
    } else {
        "本步教案提示（Generator 生成，随步骤保存）".to_string()
    };
    let used = level.min(max.max(1));
    pending.hints_revealed = pending.hints_revealed.max(level);
    pending.hints_used = pending.hints_used.max(used);
    pending.updated_at = now();
    let _ = save_pending(pending);
    session.learner.hints_used = pending.hints_used;
    session.learner.hints_total = total;
    // Intentionally not saving session here to keep this helper simple; caller saves if needed.
    let _ = direction;
    AgentHintView {
        index: level,
        text,
        total,
        used,
        max: max.max(used),
        remaining: max.saturating_sub(used),
        source,
        offline,
        label,
        prompt_version: "manifest-hints-v1".into(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentGradeView {
    pub attempt_id: String,
    pub verdict: String,
    pub correct: bool,
    pub passed: bool,
    pub score: f64,
    pub feedback: String,
    pub error_attribution: String,
    pub error_attribution_zh: String,
    pub next_step: String,
    pub attempt_index: u32,
    pub attempts_count: u32,
    pub hints_used: u32,
    pub unit_id: String,
    pub step_id: String,
    pub can_next: bool,
    pub progress: Value,
    pub source: String,
}

pub fn grade_view_from_outcome(outcome: &GradeOutcome) -> AgentGradeView {
    let log = state::parse_log(&outcome.session.direction);
    let done = log.items.iter().filter(|i| i.state == "x").count();
    let total = log.items.len();
    AgentGradeView {
        attempt_id: outcome.attempt.attempt_id.clone(),
        verdict: outcome.verdict.verdict.clone(),
        correct: outcome.verdict.correct,
        passed: outcome.verdict.verdict == "pass" || outcome.verdict.correct,
        score: outcome.verdict.score,
        feedback: outcome.verdict.feedback.clone(),
        error_attribution: outcome.verdict.error_attribution.clone(),
        error_attribution_zh: outcome.verdict.error_attribution_zh.clone(),
        next_step: outcome.verdict.next_step.clone(),
        attempt_index: outcome.attempt.attempt_index,
        attempts_count: outcome.pending.attempts_count,
        hints_used: outcome.attempt.hints_used,
        unit_id: outcome.attempt.unit_id.clone(),
        step_id: outcome.attempt.step_id.clone(),
        can_next: outcome.verdict.verdict == "pass" || outcome.verdict.correct,
        progress: json!({"done": done, "total": total, "items": log.items}),
        source: "agent-grader".into(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentReviewView {
    pub text: String,
    /// model / offline / degraded
    pub source: String,
    pub offline: bool,
    pub degraded: bool,
    pub error: String,
    pub prompt_version: String,
}

pub async fn run_review_explanation(
    client: &dyn RoleClient,
    budget: &mut AgentBudget,
    direction: &str,
    pending: &mut AgentPending,
    session: &mut AgentSession,
    cancel: &CancelToken,
) -> Result<AgentReviewView, String> {
    if pending.attempts_count == 0 && session.learner.attempts.is_empty() {
        return Err("提交并判定后才能复盘".into());
    }
    let prompt = conductor_review_prompt(pending, &session.learner);
    let reply = call_role(
        client,
        budget,
        "Conductor",
        "post_submit_review",
        PROMPT_VERSION_REVIEW_TEXT,
        &prompt,
        cancel,
    )
    .await;
    let (text, source, offline, degraded, error) = match reply {
        Ok(r) => {
            let t = strip_fences(&r.content);
            let t = t.lines().take(12).collect::<Vec<_>>().join("\n").trim().to_string();
            if t.is_empty() {
                (local_review_text(pending, &session.learner), "offline".into(), true, true, "模型返回空复盘".into())
            } else {
                (cap_chars(&t, 600), "model".into(), false, false, String::new())
            }
        }
        Err(e) if e == "已取消" => return Err(e),
        Err(e) => {
            (local_review_text(pending, &session.learner), "offline".into(), true, true, e)
        }
    };
    if source == "model" {
        let _ = state::append_round_review(direction, &text);
    }
    record_budget(session, budget);
    pending.last_review = text.clone();
    pending.updated_at = now();
    let _ = save_pending(pending);
    let _ = save_session(session);
    Ok(AgentReviewView {
        text,
        source,
        offline,
        degraded,
        error,
        prompt_version: PROMPT_VERSION_REVIEW_TEXT.into(),
    })
}

fn local_review_text(pending: &AgentPending, learner: &LearnerState) -> String {
    let last = learner.attempts.last();
    match last {
        Some(a) => {
            if a.correct {
                format!(
                    "离线复盘（未调用模型）：你在「{}」提交的答案正确。下一步：{}",
                    cap_chars(&pending.task, 40),
                    a.next_step
                )
            } else {
                format!(
                    "离线复盘（未调用模型）：本次归因「{}」。{} 下一步：{}",
                    a.error_attribution_zh,
                    cap_chars(&a.feedback, 80),
                    a.next_step
                )
            }
        }
        None => "离线复盘（未调用模型）：还没有可用作答记录。".into(),
    }
}

// ---------------------------------------------------------------- context summaries for tests/prompts

pub fn learner_state_summary(learner: &LearnerState) -> String {
    let last = learner.attempts.last();
    match last {
        Some(a) => format!(
            "attempts={} last_verdict={} last_attribution={}({}) last_feedback={} hints_used={} page_feedback={}",
            learner.attempts.len(),
            a.verdict,
            a.error_attribution,
            a.error_attribution_zh,
            cap_chars(&a.feedback, 80),
            learner.hints_used,
            learner
                .feedback_events
                .last()
                .map(|f| f.text.clone())
                .unwrap_or_default()
        ),
        None => format!(
            "attempts=0 hints_used={} page_feedback={}",
            learner.hints_used,
            learner
                .feedback_events
                .last()
                .map(|f| f.text.clone())
                .unwrap_or_default()
        ),
    }
}

/// Attempts summary used in responses/tests; keeps structured payload untouched.
pub fn multi_task_summary(payload: &Value) -> (usize, bool) {
    let answers = payload
        .pointer("/value/answers")
        .or_else(|| payload.get("answers"));
    match answers {
        Some(Value::Array(a)) => (a.len(), true),
        Some(Value::Object(o)) => (o.len(), true),
        _ => (0, false),
    }
}

// keep unused warning away for helpers used only by future UI/tests
#[allow(dead_code)]
pub fn pending_page_context_text(pending: &AgentPending) -> String {
    pending
        .page_context
        .pointer("/audit/visible_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

#[allow(dead_code)]
pub fn validate_budget_caps() -> (u64, Duration, u32, u32, u32, u32) {
    (
        STAGE_TOKEN_CAP,
        Duration::from_secs(STAGE_WALL_CAP_SECS),
        MAX_REVIEW_ROUNDS,
        MAX_GENERATOR_REVISIONS,
        MAX_LAYOUT_REPAIRS,
        MAX_LOCAL_REVISIONS,
    )
}

// Ensure coach module is linked for future reuse tests / compatibility notes.
#[allow(dead_code)]
pub fn hint_policy_version() -> &'static str {
    coach::SCAFFOLD_POLICY_VERSION
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    type FakeOutcome = Result<RoleReply, LlmError>;

    struct FakeClient {
        queue: Mutex<VecDeque<Box<dyn Fn(&str) -> FakeOutcome + Send>>>,
        prompts: Arc<Mutex<Vec<String>>>,
        calls: Arc<Mutex<usize>>,
    }

    impl FakeClient {
        fn new(items: Vec<Box<dyn Fn(&str) -> FakeOutcome + Send>>) -> (Self, Arc<Mutex<Vec<String>>>) {
            let prompts = Arc::new(Mutex::new(Vec::new()));
            (
                FakeClient {
                    queue: Mutex::new(items.into_iter().collect()),
                    prompts: prompts.clone(),
                    calls: Arc::new(Mutex::new(0)),
                },
                prompts,
            )
        }
        fn reply(content: &str) -> Box<dyn Fn(&str) -> FakeOutcome + Send> {
            let c = content.to_string();
            Box::new(move |_| {
                Ok(RoleReply {
                    content: c.clone(),
                    tokens: 10,
                    duration_ms: 5,
                })
            })
        }
        fn err(msg: &str, kind: &'static str) -> Box<dyn Fn(&str) -> FakeOutcome + Send> {
            let m = msg.to_string();
            Box::new(move |_| {
                Err(LlmError {
                    kind,
                    status: None,
                    retryable: false,
                    message: m.clone(),
                    detail: m.clone(),
                })
            })
        }
        fn cancelled() -> Box<dyn Fn(&str) -> FakeOutcome + Send> {
            Box::new(|_| Err(LlmError::cancelled()))
        }
    }

    impl RoleClient for FakeClient {
        fn call<'a>(
            &'a self,
            prompt: &'a str,
            cancel: &'a CancelToken,
            _policy: RetryPolicy,
            _temperature: Option<f64>,
        ) -> Pin<Box<dyn Future<Output = Result<RoleReply, LlmError>> + Send + 'a>> {
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(LlmError::cancelled());
                }
                self.prompts.lock().unwrap().push(prompt.to_string());
                *self.calls.lock().unwrap() += 1;
                let f = self.queue.lock().unwrap().pop_front();
                match f {
                    Some(func) => func(prompt),
                    None => Ok(RoleReply {
                        content: "{}".into(),
                        tokens: 1,
                        duration_ms: 1,
                    }),
                }
            })
        }
    }

    fn sample_plan_json() -> Value {
        json!({
            "plan": {
                "schema_version": "learn-plan-1",
                "domain": "go",
                "domain_label": "围棋",
                "learner_profile": "零基础，想快点下棋",
                "goal": "能下完 9 路棋",
                "research": {"network_used": false, "fallback_to_model_knowledge": true, "summary": "模型知识整理", "sources_used": []},
                "stages": [{"id": "s1", "title": "基础", "goal": "气与提子", "units": [
                    {"id": "u1", "title": "棋盘与落子", "what": "认识交叉点并落一子", "why": "基础", "prerequisites": [], "acceptance_criteria": ["能在空点落子"], "teaching_approach": "图示+点击", "materials": [], "estimated_minutes": 5, "sources": []},
                    {"id": "u2", "title": "气与提子", "what": "找出白棋最后一气并提子", "why": "核心规则", "prerequisites": ["u1"], "acceptance_criteria": ["正确指出最后一气"], "teaching_approach": "棋盘点击", "materials": [], "estimated_minutes": 8, "sources": []}
                ]}],
                "sources": []
            },
            "research_md": "模型知识调研"
        })
    }

    fn sample_plan() -> LearnPlan {
        parse_plan_output(&sample_plan_json().to_string(), "能下完 9 路棋").unwrap().0
    }

    fn sample_generator_reply(step_id: &str, with_tasks: bool) -> String {
        let manifest = if with_tasks {
            json!({
                "schema_version": "agent-page-1",
                "domain": "go",
                "unit_id": "u2",
                "step_id": step_id,
                "title": "气与提子：两问",
                "task": "先选出白棋最后一气，再写出提子后的气数",
                "size_mode": "standard",
                "tasks": [
                    {"id": "t1", "prompt": "白棋最后一气坐标", "verifier": {"type": "board", "spec": {"points": [{"x": 3, "y": 6, "side": "black"}]}}, "answer_key": {"points": [{"x": 3, "y": 6, "side": "black"}]}},
                    {"id": "t2", "prompt": "提子后该位置的气数", "verifier": {"type": "numeric", "spec": {"expected": 4}}, "answer_key": {"value": 4}}
                ],
                "hints": ["数白块四方向空点", "从下方找唯一空点"],
                "sources": [],
                "teaching_approach": "先读盘面再提交两问。",
                "qa_driver": {"wrong": [{"action": "click", "selector": "#wrong"}], "submit": [{"action": "click", "selector": "#submit-btn"}], "correct": [{"action": "click", "selector": "#correct"}]}
            })
        } else {
            json!({
                "schema_version": "agent-page-1",
                "domain": "go",
                "unit_id": "u2",
                "step_id": step_id,
                "title": "气与提子：找最后一气",
                "task": "点击白棋最后一气",
                "size_mode": "compact",
                "verifier": {"type": "board", "spec": {"points": [{"x": 3, "y": 6, "side": "black"}]}},
                "answer_key": {"points": [{"x": 3, "y": 6, "side": "black"}]},
                "hints": ["数白块四方向空点", "从下方找唯一空点"],
                "sources": [],
                "teaching_approach": "棋盘点击找气。",
                "qa_driver": {"wrong": [{"action": "click", "selector": "#wrong"}], "submit": [{"action": "click", "selector": "#submit-btn"}], "correct": [{"action": "click", "selector": "#correct"}]}
            })
        };
        let payload_setup = if with_tasks {
            "function payload(){return {type:'multi',value:{answers:[{id:'t1',type:'board',value:{points:pts}},{id:'t2',type:'numeric',value:{value:4}}]}};}"
        } else {
            "function payload(){return {type:'board',value:{points:pts}};}"
        };
        format!(
            "===MANIFEST===\n{}\n===PAGE_HTML===\n<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><style>body{{background:var(--sp-bg);color:var(--sp-text);font-family:var(--sp-font);padding:18px}}#exercise{{padding:12px;border:1px solid var(--sp-line);border-radius:var(--sp-radius);}}#page-feedback{{margin-top:8px;font-size:14px}}button{{min-height:32px;font-size:14px}}</style></head><body><div id=\"exercise\"><h1 style=\"font-size:18px\">气与提子</h1><p style=\"font-size:15px\">点击白棋最后一气</p><button id=\"wrong\" type=\"button\">(3,3)</button><button id=\"correct\" type=\"button\">(3,6)</button><button id=\"submit-btn\" type=\"button\">提交</button><div id=\"page-feedback\"></div></div><div><input id=\"learner-feedback-input\"><button id=\"learner-feedback-send\">发送</button><button data-sp-feedback-chip>没听懂</button><button data-sp-feedback-chip>换个例子</button><button data-sp-feedback-chip>太简单</button></div><script>var pts=[];{setup}document.getElementById('wrong').onclick=function(){{pts=[{{x:3,y:3,side:'black'}}];}};document.getElementById('correct').onclick=function(){{pts=[{{x:3,y:6,side:'black'}}];}};document.getElementById('submit-btn').onclick=function(){{window.sparky.submit(payload());}};window.sparky.onHostMessage(function(m){{if(m.type==='feedback'){{var fb=document.getElementById('page-feedback');fb.textContent=m.payload.feedback+(m.payload.error_attribution_zh?' / '+m.payload.error_attribution_zh:'');window.sparky.event('feedback_rendered',{{attempt_id:m.payload.attempt_id,rendered:true}});}}}});document.getElementById('learner-feedback-send').onclick=function(){{window.sparky.event('learner_feedback',{{text:document.getElementById('learner-feedback-input').value||'没听懂'}});}};window.sparky.ready({{step:'{step_id}'}});</script></body></html>\n===NOTES===\nGEN_NOTES_SECRET: 图示已核对。",
            manifest,
            setup = payload_setup,
            step_id = step_id
        )
    }

    fn sample_audit() -> Value {
        json!({
            "visible_text": "气与提子 点击白棋最后一气 (3,3) (3,6) 提交",
            "controls": [{"id": "submit-btn", "text": "提交", "visible": true}],
            "svg_summary": [],
            "first_screen": {"ok": true},
            "elements": []
        })
    }

    fn sample_probe() -> Value {
        json!({
            "ready": true,
            "doc": {"overflowX": 0, "scrollHeight": 360, "clientHeight": 360},
            "text": {"length": 40, "minFont": 13, "tinyFontCount": 0},
            "edges": {"edgeHuggingCount": 0},
            "contrast": {"lowCount": 0},
            "interactive": {"smallTargetCount": 0},
            "external": [],
            "styling": {"tokenUses": 4, "blackFilledLargeShapes": 0},
            "first_screen": {"ok": true}
        })
    }

    fn sample_session(direction: &str) -> AgentSession {
        AgentSession {
            schema_version: AGENT_SESSION_SCHEMA.into(),
            direction: direction.into(),
            goal: "能下完 9 路棋".into(),
            phase: "learning".into(),
            plan_version: Some(1),
            confirmed_version: Some(1),
            plan_versions: vec![1],
            step_seq: 1,
            created_at: now(),
            ..Default::default()
        }
    }

    fn sample_pending(direction: &str, step_id: &str) -> AgentPending {
        let manifest = json!({
            "schema_version": "agent-page-1", "domain": "go", "unit_id": "u2", "step_id": step_id,
            "title": "气与提子", "task": "点击白棋最后一气", "size_mode": "standard",
            "tasks": [
                {"id": "t1", "verifier": {"type": "board", "spec": {"points": [{"x": 3, "y": 6, "side": "black"}]}}, "answer_key": {"points": [{"x": 3, "y": 6, "side": "black"}]}},
                {"id": "t2", "verifier": {"type": "numeric", "spec": {"expected": 4}}, "answer_key": {"value": 4}}
            ],
            "hints": ["数白块四方向空点", "从下方找唯一空点"],
            "sources": [], "teaching_approach": "棋盘点击"
        });
        AgentPending {
            schema_version: AGENT_PENDING_SCHEMA.into(),
            direction: direction.into(),
            plan_version: 1,
            unit_id: "u2".into(),
            unit_index: Some(1),
            step_id: step_id.into(),
            title: "气与提子".into(),
            goal: "找出白棋最后一气".into(),
            task: "点击白棋最后一气".into(),
            manifest,
            page_html: "<html><body>page</body></html>".into(),
            notes: String::new(),
            page_context: json!({"audit": sample_audit(), "probe": sample_probe()}),
            created_at: now(),
            ..Default::default()
        }
    }

    #[test]
    fn plan_diff_keeps_modified_removed_added_and_reordered() {
        let old = sample_plan();
        let mut new = old.clone();
        // modify u1 what, remove u2, add u3
        new.stages[0].units[0].what = "改成直接学气".into();
        new.stages[0].units.remove(1);
        new.stages[0].units.push(PlanUnit {
            id: "u3".into(),
            title: "禁着点".into(),
            what: "判断禁着点".into(),
            ..Default::default()
        });
        let diff = plan_diff(&old, &new);
        assert_eq!(diff.kept_unit_ids, Vec::<String>::new());
        assert_eq!(diff.modified_units.len(), 1);
        assert_eq!(diff.modified_units[0].id, "u1");
        assert_eq!(diff.removed_unit_ids, vec!["u2".to_string()]);
        assert_eq!(diff.added_units.len(), 1);
        assert_eq!(diff.added_units[0].id, "u3");
        assert!(!diff.reordered);
        // reorder case
        let mut re = old.clone();
        re.stages[0].units.swap(0, 1);
        let d2 = plan_diff(&old, &re);
        assert!(d2.reordered);
        assert_eq!(d2.kept_unit_ids.len(), 2);
    }

    #[test]
    fn plan_parse_and_negotiation_diff_and_version_meta() {
        let old = sample_plan();
        let fb = "太基础，跳过棋盘介绍，直接气与提子";
        let new_json = json!({
            "plan": {
                "schema_version": "learn-plan-1", "domain": "go", "domain_label": "围棋", "goal": "能下完 9 路棋",
                "research": {"network_used": false, "fallback_to_model_knowledge": true, "summary": "模型知识", "sources_used": []},
                "stages": [{"id": "s1", "title": "基础", "goal": "气与提子", "units": [
                    {"id": "u2", "title": "气与提子（提前）", "what": "找出白棋最后一气并提子", "why": "核心规则", "prerequisites": [], "acceptance_criteria": ["正确指出最后一气"], "teaching_approach": "棋盘点击", "materials": [], "estimated_minutes": 8, "sources": []}
                ]}],
                "sources": []
            },
            "negotiation_md": "删除了棋盘入门 u1，把气与提子提前为第一单元。",
            "changes": {"removed_unit_ids": ["u1"], "modified_units": [{"id": "u2", "reason": "前置清空"}]}
        });
        let (new_plan, reply, md, diff) =
            parse_negotiation_output(&new_json.to_string(), &old.goal, &old, fb).unwrap();
        assert!(reply.contains("删除"));
        assert!(md.contains("提前"));
        let diff = diff.unwrap();
        assert_eq!(diff.removed_unit_ids, vec!["u1".to_string()]);
        assert_eq!(diff.modified_units.len(), 1);
        assert_eq!(diff.modified_units[0].id, "u2");
        let _ = new_plan;
    }

    #[test]
    fn reviewer_gate_blocks_critical_or_major_and_accepts_minor_only() {
        let (client, _p) = FakeClient::new(vec![]);
        let _ = client;
        let pass_minor: ReviewerVerdict = parse_reviewer_output(
            r#"{"pass":true,"confidence":"high","summary":"ok","issues":[{"severity":"minor","category":"teaching","description":"小瑕疵"}],"checked":{}}"#,
        )
        .unwrap();
        assert!(pass_minor.gate_pass());
        let bad_with_critical: ReviewerVerdict = parse_reviewer_output(
            r#"{"pass":true,"summary":"contradiction","issues":[{"severity":"critical","category":"domain_correctness","description":"答案键写反"}]}"#,
        )
        .unwrap();
        assert!(!bad_with_critical.gate_pass(), "pass=true + critical must still fail gate");
        let fail_major: ReviewerVerdict = parse_reviewer_output(
            r#"{"pass":false,"summary":"首屏不可见","issues":[{"severity":"major","category":"layout","description":"main exercise below fold"}]}"#,
        )
        .unwrap();
        assert!(!fail_major.gate_pass());
        assert_eq!(fail_major.blocking_issues().len(), 1);
    }

    #[test]
    fn validation_enforces_contract_security_multitask_and_fallback_passes() {
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let reply = sample_generator_reply(&step_id, true);
        let (m, html, _) = parse_generator_output(&reply).unwrap();
        let m = normalize_manifest_for_step(&m, "go", "u2", &step_id, "t", "task");
        let v = validate_page(&m, &html);
        assert!(v.ok, "valid multi-task page should pass: {:?}", v.issues);
        assert!(v.token_uses >= 1);
        // External URL must fail static self-containment.
        let bad_html = html.replace("</style>", "body{background:url(https://evil.example/a.png)}</style>");
        let v2 = validate_page(&m, &bad_html);
        assert!(!v2.ok && v2.issues.iter().any(|i| i.contains("external URL")));
        // Missing feedback channel must fail.
        let bad_html2 = html.replace("page-feedback", "other-box");
        let v3 = validate_page(&m, &bad_html2);
        assert!(!v3.ok && v3.issues.iter().any(|i| i.contains("page-feedback")));
        // Mismatched answer key must fail.
        let mut bad_m = m.clone();
        bad_m["tasks"][1]["answer_key"]["value"] = json!(5);
        let v4 = validate_page(&bad_m, &html);
        assert!(!v4.ok && v4.issues.iter().any(|i| i.contains("disagree")));
        let fb = fallback_candidate("go", 1, &unit, &step_id, "goal", "测试降级");
        let fv = validate_page(&fb.manifest, &fb.page_html);
        assert!(fv.ok, "fallback page must satisfy contract: {:?}", fv.issues);
        assert!(fb.degraded && fb.fallback_reason.contains("测试降级"));
        assert_eq!(fb.manifest["step_id"], json!(step_id));
    }

    #[test]
    fn render_checks_feed_hard_and_warnings_and_first_screen() {
        let mut probe = sample_probe();
        let audit = sample_audit();
        let ok = evaluate_render_checks(&probe, &audit, true, "");
        assert!(ok.ok, "{:?}", ok.hard);
        probe["doc"]["overflowX"] = json!(12);
        probe["edges"]["edgeHuggingCount"] = json!(2);
        probe["text"]["minFont"] = json!(10);
        probe["text"]["tinyFontCount"] = json!(3);
        let bad_audit = json!({"visible_text": "x", "first_screen": {"ok": false, "reason": "submit below fold"}});
        let r = evaluate_render_checks(&probe, &bad_audit, true, "");
        assert!(!r.ok);
        assert!(r.hard.iter().any(|x| x.contains("horizontal_overflow")));
        assert!(r.hard.iter().any(|x| x.contains("edge_hugging")));
        assert!(r.hard.iter().any(|x| x.contains("tiny_font")));
        assert!(r.hard.iter().any(|x| x.contains("main_exercise_below_fold")));
        assert!(r.warnings.iter().any(|x| x.contains("small_font_count")));
        let load_fail = evaluate_render_checks(&sample_probe(), &sample_audit(), false, "srcdoc script error");
        assert!(!load_fail.ok && load_fail.hard.iter().any(|x| x.contains("page_load_failed")));
        assert!(load_fail.hard.iter().any(|x| x.contains("page_ready_missing")));
    }

    #[test]
    fn generator_repairs_validation_bounded_then_falls_back() {
        let (_g, _d) = state::test_root("agent-val-fallback");
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let decision = NextStepDecision {
            unit_id: "u2".into(),
            unit_title: "气与提子".into(),
            goal: "找出白棋最后一气".into(),
            generator_brief: "".into(),
            adaptation: json!({}),
            conductor_note: "".into(),
            used_conductor: false,
        };
        // Always invalid (no tokens / no feedback ids / no script).
        let bad = "===MANIFEST===\n{\"schema_version\":\"agent-page-1\",\"domain\":\"go\",\"unit_id\":\"u2\",\"step_id\":\"x\",\"title\":\"t\",\"task\":\"q\",\"size_mode\":\"standard\",\"verifier\":{\"type\":\"choice\",\"spec\":{\"expected\":[\"A\"]}},\"answer_key\":{\"choice\":\"A\"},\"hints\":[],\"sources\":[],\"teaching_approach\":\"x\"}\n===PAGE_HTML===\n<html><body><script>window.sparkle = 1;</script></body></html>\n===NOTES===\nbad";
        let c = FakeClient::reply(bad);
        let (client, prompts) = FakeClient::new(vec![c, FakeClient::reply(bad), FakeClient::reply(bad), FakeClient::reply(bad)]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let out = futures_lite_block(run_generate_candidate(
            &client,
            &mut budget,
            "围棋",
            &plan,
            &unit,
            &decision,
            &LearnerState::default(),
            &step_id,
            1,
            &cancel,
        ))
        .unwrap();
        assert!(out.fallback, "invalid generations must end in safe fallback");
        assert!(out.candidate.degraded);
        assert!(out.candidate.fallback_reason.contains("静态校验"));
        assert_eq!(out.candidate.step_id, step_id, "step_id owned by orchestrator");
        assert!(validate_page(&out.candidate.manifest, &out.candidate.page_html).ok);
        // initial + MAX_VALIDATION_REPAIRS=2 => at most 3 generator calls
        assert_eq!(prompts.lock().unwrap().len(), 3);
    }

    #[test]
    fn degraded_candidate_finalizes_safely_without_reviewer_call() {
        let (_g, _d) = state::test_root("agent-degraded-fast");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["气与提子".into()]).unwrap();
        state::set_current(direction);
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let mut cand = fallback_candidate(direction, 1, &unit, &step_id, "找最后一气", "超时安全降级");
        cand.validation = validate_page(&cand.manifest, &cand.page_html);
        assert!(cand.validation.ok);
        let mut sess = sample_session(direction);
        let (client, prompts) = FakeClient::new(vec![]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let out = futures_lite_block(run_review_round(
            &client, &mut budget, direction, &plan, &unit, sess.clone(), cand,
            &sample_audit(), &sample_probe(), true, "", &cancel,
        ))
        .unwrap();
        assert_eq!(out.status, "ready");
        assert!(out.degraded);
        assert!(!out.reviewer_called);
        assert_eq!(prompts.lock().unwrap().len(), 0, "degraded fallback must not call Reviewer model");
        let pending = out.pending.unwrap();
        assert!(pending.degraded);
        assert_eq!(pending.step_id, step_id);
        assert!(validate_page(&pending.manifest, &pending.page_html).ok);
        let _ = sess;
    }

    #[test]
    fn review_loop_is_bounded_then_safe_fallback_and_role_contexts_isolated() {
        let (_g, _d) = state::test_root("agent-review-loop");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["棋盘与落子".into(), "气与提子".into()]).unwrap();
        state::set_current(direction);
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let gen_reply = sample_generator_reply(&step_id, false);
        let (g_m, g_html, _) = parse_generator_output(&gen_reply).unwrap();
        let g_m = normalize_manifest_for_step(&g_m, "go", "u2", &step_id, "t", "q");
        let mut candidate = AgentCandidate {
            schema_version: AGENT_CANDIDATE_SCHEMA.into(),
            direction: direction.into(),
            plan_version: 1,
            unit_id: "u2".into(),
            step_id: step_id.clone(),
            title: "气与提子".into(),
            goal: "找最后一气".into(),
            task: "点击白棋最后一气".into(),
            manifest: g_m,
            page_html: g_html,
            notes: "GEN_NOTES_SECRET".into(),
            validation: ValidationReport { ok: true, ..Default::default() },
            created_at: now(),
            ..Default::default()
        };
        let mut session = sample_session(direction);
        session.plan_version = Some(1);
        session.confirmed_version = Some(1);
        let fail_review = r##"{"pass":false,"confidence":"high","summary":"答案键矛盾","issues":[{"severity":"major","category":"answer_key","location":"#exercise","description":"答案与题意不一致","evidence":"重算","suggestion":"修正答案键"}],"checked":{}}"##;
        let mut items: Vec<Box<dyn Fn(&str) -> FakeOutcome + Send>> = Vec::new();
        // 3 reviewer calls fail; 2 generator revisions between them; final fallback (no more call)
        items.push(FakeClient::reply(fail_review)); // review1
        items.push(FakeClient::reply(&gen_reply)); // revision1
        items.push(FakeClient::reply(fail_review)); // review2
        items.push(FakeClient::reply(&gen_reply)); // revision2
        items.push(FakeClient::reply(fail_review)); // review3 -> cap -> fallback
        let (client, prompts) = FakeClient::new(items);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let audit = sample_audit();
        let probe = sample_probe();
        let mut rounds = 0u32;
        let mut pending_out: Option<AgentPending> = None;
        loop {
            let out = futures_lite_block(run_review_round(
                &client,
                &mut budget,
                direction,
                &plan,
                &unit,
                session.clone(),
                candidate.clone(),
                &audit,
                &probe,
                true,
                "",
                &cancel,
            ))
            .unwrap();
            rounds += 1;
            session = load_session(direction).unwrap_or(session);
            candidate = out.candidate.clone();
            if out.status == "ready" {
                pending_out = out.pending;
                assert!(out.degraded, "cap must degrade");
                break;
            }
            save_session(&session).unwrap();
            save_candidate(&candidate).unwrap();
            assert!(rounds < 10, "review loop must terminate");
        }
        assert_eq!(candidate.review_round, MAX_REVIEW_ROUNDS);
        assert_eq!(candidate.total_revisions, MAX_GENERATOR_REVISIONS);
        let pending = pending_out.expect("fallback pending");
        assert!(pending.degraded);
        assert!(pending.fallback_reason.contains("安全教学卡") || pending.fallback_reason.contains("降级"));
        assert_eq!(pending.step_id, step_id);
        // fallback page valid
        assert!(validate_page(&pending.manifest, &pending.page_html).ok);
        // role context independence: Reviewer calls must never see Generator notes marker;
        // Generator revision prompts must never see Reviewer summary? They may see structured
        // issues (description/suggestion), but not the notes. Check recorded prompts.
        let ps = prompts.lock().unwrap();
        let reviewer_prompts: Vec<&String> = ps.iter().filter(|p| p.contains("独立审校")).collect();
        assert_eq!(reviewer_prompts.len(), 3);
        for p in &reviewer_prompts {
            assert!(!p.contains("GEN_NOTES_SECRET"), "Reviewer must not see Generator notes");
        }
        let gen_prompts: Vec<&String> = ps.iter().filter(|p| p.contains("修复任务")).collect();
        assert_eq!(gen_prompts.len(), 2);
        for p in &gen_prompts {
            assert!(p.contains("答案与题意不一致"), "revision sees structured issues only");
        }
        // trace includes role/stage/prompt_version/tokens/duration fields
        let trace = std::fs::read_to_string(state::root_dir().join("trace.jsonl")).unwrap_or_default();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert!(last["stage"].as_str().unwrap().starts_with("agent:Reviewer:"));
        assert_eq!(last["model"], "deepseek-flash");
        assert!(!last["prompt_version"].as_str().unwrap_or("").is_empty());
        assert!(last.get("duration_ms").is_some());
        assert!(last.get("tokens").is_some());
        assert!(last["note"].as_str().unwrap().contains("role=Reviewer"));
    }

    #[test]
    fn review_pass_finalizes_pending_and_step_payload_has_first_screen_context() {
        let (_g, _d) = state::test_root("agent-review-pass");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["棋盘与落子".into(), "气与提子".into()]).unwrap();
        state::set_current(direction);
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let gen_reply = sample_generator_reply(&step_id, true);
        let (g_m, g_html, _) = parse_generator_output(&gen_reply).unwrap();
        let g_m = normalize_manifest_for_step(&g_m, "go", "u2", &step_id, "t", "q");
        let candidate = AgentCandidate {
            schema_version: AGENT_CANDIDATE_SCHEMA.into(),
            direction: direction.into(),
            plan_version: 1,
            unit_id: "u2".into(),
            step_id: step_id.clone(),
            title: "气与提子：两问".into(),
            goal: "找最后一气并理解提子".into(),
            task: "两问".into(),
            manifest: g_m,
            page_html: g_html,
            notes: "GEN_NOTES_SECRET".into(),
            validation: ValidationReport { ok: true, ..Default::default() },
            created_at: now(),
            ..Default::default()
        };
        let mut session = sample_session(direction);
        let pass_review = r#"{"pass":true,"confidence":"high","summary":"语义与多题一致，通过","issues":[{"severity":"minor","category":"teaching","description":"措辞可优化"}],"checked":{}}"#;
        let (client, prompts) = FakeClient::new(vec![FakeClient::reply(pass_review)]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let out = futures_lite_block(run_review_round(
            &client,
            &mut budget,
            direction,
            &plan,
            &unit,
            session.clone(),
            candidate,
            &sample_audit(),
            &sample_probe(),
            true,
            "",
            &cancel,
        ))
        .unwrap();
        assert_eq!(out.status, "ready");
        assert!(!out.degraded);
        let pending = out.pending.unwrap();
        assert_eq!(pending.step_id, step_id);
        assert!(pending.page_context.get("audit").is_some());
        // Reviewer prompt saw manifest with tasks + multi-task answer keys, not notes.
        let p = &prompts.lock().unwrap()[0];
        assert!(p.contains("\"tasks\""));
        assert!(p.contains("GEN_NOTES_SECRET") == false);
        assert!(p.contains("真实渲染 DOM 审计"));
    }

    #[test]
    fn cancelled_call_returns_cancelled_and_never_falls_back() {
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let decision = NextStepDecision::default();
        let (client, _p) = FakeClient::new(vec![FakeClient::cancelled()]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        cancel.cancel();
        let r = futures_lite_block(run_generate_candidate(
            &client,
            &mut budget,
            "围棋",
            &plan,
            &unit,
            &decision,
            &LearnerState::default(),
            &step_id,
            1,
            &cancel,
        ));
        assert_eq!(r.unwrap_err(), "已取消");
        // budget wall clock guard
        let b0 = AgentBudget::new(1000, Duration::from_millis(0));
        assert!(b0.check(&CancelToken::new()).unwrap_err().contains("超时"));
        let b1 = AgentBudget::new(0, Duration::from_secs(10));
        assert!(b1.check(&CancelToken::new()).unwrap_err().contains("token"));
    }

    #[test]
    fn grader_passes_multitask_payload_through_and_records_step_id_in_md() {
        let (_g, _d) = state::test_root("agent-grade-multi");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["棋盘与落子".into(), "气与提子".into()]).unwrap();
        state::set_current(direction);
        let step_id = make_step_id(1, "u2", 7);
        let mut pending = sample_pending(direction, &step_id);
        let mut session = sample_session(direction);
        session.step_seq = 7;
        session.current_unit_index = Some(1);
        let payload = json!({
            "type": "multi",
            "value": {"answers": [
                {"id": "t1", "type": "board", "value": {"points": [{"x": 3, "y": 6, "side": "black"}]}},
                {"id": "t2", "type": "numeric", "value": {"value": 4}}
            ]}
        });
        let grader_reply = r#"{"verdict":"pass","correct":true,"score":1,"feedback":"两问都正确：最后一气在 (3,6)，提子后该点四气。","error_attribution":"none","next_step":"下一步练习禁着点。","reasoning_summary":"重算白块气与坐标一致"}"#;
        let (client, prompts) = FakeClient::new(vec![FakeClient::reply(grader_reply)]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let out = futures_lite_block(run_grader(
            &client,
            &mut budget,
            direction,
            &mut pending,
            &mut session,
            &payload,
            2,
            &cancel,
        ))
        .unwrap();
        assert_eq!(out.attempt.payload, payload, "structured multi-task payload must pass through unchanged");
        assert_eq!(out.verdict.verdict, "pass");
        assert_eq!(out.verdict.error_attribution_zh, "无（回答正确）");
        let (n, is_multi) = multi_task_summary(&payload);
        assert_eq!((n, is_multi), (2, true));
        let gp = &prompts.lock().unwrap()[0];
        assert!(gp.contains("\"tasks\""));
        assert!(gp.contains("\"t1\"") && gp.contains("\"t2\""));
        assert!(gp.contains("multi"));
        // md log new round parse preserves optional step/unit metadata and old lines parse.
        let log = state::parse_log(direction);
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].step_id, step_id);
        assert_eq!(log.rounds[0].unit_id, "u2");
        assert_eq!(log.rounds[0].verifier, "agent-grader");
        assert!(log.rounds[0].verdict.contains("Agent Grader"));
        assert_eq!(log.items[1].state, "x");
        let raw = std::fs::read_to_string(state::root_dir().join("logs").join(format!("{}.md", direction))).unwrap();
        assert!(raw.contains("- 步骤："));
        assert!(raw.contains("- 单元：u2"));
        // old log (no step/unit) still parses
        let old = state::parse_log_text("# forge - 旧\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧项\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧反馈\n");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.rounds[0].step_id, "");
        // wrong attempt localizes attribution and records wrong payload + error point
        let grader_wrong = r#"{"verdict":"retry","correct":false,"score":0,"feedback":"第 2 题把提子后的气数写成 3 了，应为 4。","error_attribution":"wrong_value","next_step":"重新数一遍该点四个方向。","reasoning_summary":"t2 wrong"}"#;
        let (client2, _p2) = FakeClient::new(vec![FakeClient::reply(grader_wrong)]);
        let wrong_payload = json!({"type":"multi","value":{"answers":[{"id":"t1","type":"board","value":{"points":[{"x":3,"y":6,"side":"black"}]}},{"id":"t2","type":"numeric","value":{"value":3}}]}});
        let out2 = futures_lite_block(run_grader(
            &client2,
            &mut budget,
            direction,
            &mut pending,
            &mut session,
            &wrong_payload,
            2,
            &cancel,
        ))
        .unwrap();
        assert_eq!(out2.attempt.error_attribution, "wrong_value");
        assert_eq!(out2.attempt.error_attribution_zh, "数值错误");
        assert!(!out2.verdict.correct);
        assert_eq!(session.learner.wrong_payloads.len(), 1);
        let log2 = state::parse_log(direction);
        assert_eq!(log2.rounds.len(), 2);
        assert_eq!(log2.rounds[1].step_id, step_id);
        assert!(log2.rounds[1].error_point.contains("第 2 题"));
        let nb = state::notebook_entries(direction);
        assert!(nb.iter().any(|e| e.tag == "数值错误"), "notebook should aggregate localized attribution: {:?}", nb);
    }

    #[test]
    fn local_revision_keeps_step_id_and_is_bounded_and_traced() {
        let (_g, _d) = state::test_root("agent-local-rev");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["气与提子".into()]).unwrap();
        state::set_current(direction);
        let plan = sample_plan();
        let unit = plan.unit_by_id("u2").unwrap().clone();
        let step_id = make_step_id(1, "u2", 1);
        let pending = sample_pending(direction, &step_id);
        let conductor_reply = r#"{"intent":"clarify_example","action":"revise_page","guidance_for_generator":"换成单颗白子的例子，保留点击找气交互","updated_preferences":["更直观例子"],"ack_to_learner":"好的，我换一个更简单的例子。"}"#;
        let gen_reply = sample_generator_reply(&step_id, false).replace("(3,6)", "(4,5)");
        let (client, prompts) = FakeClient::new(vec![
            FakeClient::reply(conductor_reply),
            FakeClient::reply(&gen_reply),
        ]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let out = futures_lite_block(run_local_revision(
            &client,
            &mut budget,
            direction,
            &plan,
            &unit,
            &pending,
            "没听懂，换个例子",
            &cancel,
            0,
        ))
        .unwrap();
        assert_eq!(out.intent, "clarify_example");
        assert_eq!(out.candidate.step_id, step_id, "local revision keeps unit/step_id");
        assert_eq!(out.candidate.unit_id, "u2");
        assert_eq!(out.candidate.manifest["step_id"], json!(step_id));
        assert!(out.candidate.local_revision);
        let ps = prompts.lock().unwrap();
        assert_eq!(ps.len(), 2);
        assert!(ps[0].contains("没听懂，换个例子"));
        assert!(ps[1].contains("换成单颗白子的例子"));
        // bound
        let err = futures_lite_block(run_local_revision(
            &client,
            &mut budget,
            direction,
            &plan,
            &unit,
            &pending,
            "太简单",
            &cancel,
            MAX_LOCAL_REVISIONS,
        ))
        .unwrap_err();
        assert!(err.contains("上限"));
    }

    #[test]
    fn next_step_selection_and_step_ids_change_across_units() {
        let plan = sample_plan();
        let mut items = vec![
            state::MapItem { text: "棋盘与落子".into(), state: "x".into() },
            state::MapItem { text: "气与提子".into(), state: " ".into() },
        ];
        assert_eq!(deterministic_next_unit(&plan, &items, "").unwrap().0, 1);
        items[1].state = "s".into();
        assert!(deterministic_next_unit(&plan, &items, "").is_none());
        let s1 = make_step_id(1, "u1", 1);
        let s2 = make_step_id(1, "u2", 2);
        assert_ne!(s1, s2);
        assert!(s2.contains("u2"));
        // parsing conductor next decision valid + fallback invalid unit
        let reply = json!({
            "unit_id": "u2", "unit_title": "气与提子", "goal": "找气", "adaptation": {"signals_used": ["错选 (3,3)"], "focus_rationale": "针对性练习"},
            "generator_brief": "用同型棋形练习", "conductor_note": "ok"
        });
        let (client, _p) = FakeClient::new(vec![FakeClient::reply(&reply.to_string())]);
        let mut budget = AgentBudget::standard();
        let cancel = CancelToken::new();
        let mut sess = sample_session("围棋");
        sess.current_unit_id = "u1".into();
        let mut items2 = vec![
            state::MapItem { text: "棋盘与落子".into(), state: "x".into() },
            state::MapItem { text: "气与提子".into(), state: " ".into() },
        ];
        let d = futures_lite_block(run_next_step_decision(&client, &mut budget, &plan, &sess, &items2, &cancel))
            .unwrap()
            .unwrap();
        assert_eq!(d.unit_id, "u2");
        assert_eq!(d.used_conductor, true);
        // invalid/completed unit id -> deterministic next unpassed
        items2[1].state = " ".to_string();
        let bad_reply = json!({"unit_id":"u1"});
        let (client2, _p2) = FakeClient::new(vec![FakeClient::reply(&bad_reply.to_string())]);
        let d2 = futures_lite_block(run_next_step_decision(&client2, &mut budget, &plan, &sess, &items2, &cancel))
            .unwrap()
            .unwrap();
        assert_eq!(d2.unit_id, "u2");
        assert_eq!(d2.used_conductor, true);
    }

    #[test]
    fn agent_artifacts_export_import_roundtrip_and_no_keys_and_old_export_compatible() {
        let (_g, _d) = state::test_root("agent-export-src");
        let direction = "围棋";
        state::ensure_direction(direction, "能下完 9 路棋", &["棋盘与落子".into(), "气与提子".into()]).unwrap();
        state::set_current(direction);
        let plan = sample_plan();
        let meta = PlanVersionMeta {
            schema_version: AGENT_PLAN_SCHEMA.into(),
            version: 1,
            created_at: now(),
            research_md: "调研".into(),
            negotiation_md: "初始".into(),
            reply: "初始".into(),
            ..Default::default()
        };
        save_plan_version(direction, &plan, &meta).unwrap();
        let mut sess = sample_session(direction);
        sess.role_usage.push(RoleUsage { role: "Conductor".into(), stage: "research_plan".into(), prompt_version: PROMPT_VERSION_PLAN.into(), tokens: 123, duration_ms: 456, ok: true, error: String::new() });
        save_session(&sess).unwrap();
        let pending = sample_pending(direction, &make_step_id(1, "u2", 1));
        save_pending(&pending).unwrap();
        // no keys in artifacts
        let dir = state::agent_dir(direction).unwrap();
        let mut all_text = String::new();
        for f in walk_files(&dir) {
            all_text.push_str(&std::fs::read_to_string(&f).unwrap_or_default());
        }
        assert!(!all_text.contains("sk-"), "agent artifacts must never store API keys");
        let entries = state::export_entries().unwrap();
        assert!(entries.iter().any(|(n, _)| n == "logs/agent/围棋/session.json"));
        assert!(entries.iter().any(|(n, _)| n == "logs/agent/围棋/plans/v1.json"));
        assert!(entries.iter().any(|(n, _)| n == "logs/agent/围棋/pending.json"));
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let _d2 = state::set_root_for_test("agent-export-dst");
        // old pending pre-existing should be cleared/restored according to package
        state::clear_agent(direction);
        assert!(load_session(direction).is_none());
        let entries2 = crate::zipmini::read_zip(&bytes).unwrap();
        let outcome = state::import_entries_with_outcome(&entries2).unwrap();
        assert!(outcome.direction_count >= 1);
        let imported_sess = load_session(direction).unwrap();
        assert_eq!(imported_sess.plan_version, Some(1));
        assert_eq!(imported_sess.role_usage[0].tokens, 123);
        let imported_plan = load_plan_version(direction, 1).unwrap();
        assert_eq!(imported_plan.units_flat().len(), 2);
        let imported_pending = load_pending(direction).unwrap();
        assert_eq!(imported_pending.step_id, pending.step_id);
        assert!(imported_pending.page_html.contains("<html>"));
        // old export without agent files imports cleanly and does not leave stale agent dir
        let old_entries: Vec<(String, Vec<u8>)> = entries2
            .into_iter()
            .filter(|(n, _)| !n.starts_with("logs/agent/"))
            .collect();
        let _d3 = state::set_root_for_test("agent-export-old");
        let old_bytes = crate::zipmini::write_zip(&old_entries).unwrap();
        let parsed = crate::zipmini::read_zip(&old_bytes).unwrap();
        state::import_entries(&parsed).unwrap();
        assert!(load_session(direction).is_none(), "old export clears agent session to avoid stale resume");
    }

    fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    out.extend(walk_files(&p));
                } else {
                    out.push(p);
                }
            }
        }
        out
    }

    // Small local block_on using tokio runtime available in the binary.
    fn futures_lite_block<F: Future>(fut: F) -> F::Output {
        tauri::async_runtime::block_on(fut)
    }

    #[test]
    fn research_context_with_real_web_sources_is_cited_honestly() {
        let web = WebResearch {
            network_used: true,
            note: "已抓取 1 个维基百科来源".into(),
            sources: vec![crate::research::WebSource {
                title: "Go (game)".into(),
                url: "https://en.wikipedia.org/wiki/Go_%28game%29".into(),
                extract: "Go is an abstract strategy board game.".into(),
            }],
        };
        let prompt = conductor_plan_prompt("能下完 9 路棋", "围棋", "", Some(&web));
        assert!(prompt.contains("https://en.wikipedia.org/wiki/Go_%28game%29"));
        assert!(prompt.contains("network_used=true"));
        assert!(!prompt.contains("当前运行时未提供联网抓取"));

        let mut plan = sample_plan();
        plan.research.network_used = false;
        plan.research.fallback_to_model_knowledge = true;
        plan.research.sources_used.clear();
        plan.sources.clear();
        let mut research_md = String::new();
        apply_research_context(&mut plan, &mut research_md, Some(&web));
        assert!(plan.research.network_used);
        assert!(!plan.research.fallback_to_model_knowledge);
        assert_eq!(plan.research.sources_used.len(), 1);
        assert_eq!(plan.research.sources_used[0].url, "https://en.wikipedia.org/wiki/Go_%28game%29");
        assert!(plan.sources.iter().any(|s| s.url == "https://en.wikipedia.org/wiki/Go_%28game%29"));
        assert!(research_md.contains("https://en.wikipedia.org/wiki/Go_%28game%29"));
    }

    #[test]
    fn research_fallback_uses_calm_honest_status_without_scary_error_banner() {
        let web = WebResearch::model_fallback("联网检索超时，已基于模型知识生成计划（未联网检索）");
        let prompt = conductor_plan_prompt("能下完 9 路棋", "围棋", "", Some(&web));
        assert!(prompt.contains("network_used=false"));
        assert!(prompt.contains("已基于模型知识整理（未联网检索）"));
        assert!(prompt.contains("严禁写“没有抓取到网上的信息"));

        let mut plan = sample_plan();
        plan.research.summary = "没有抓取到网上的信息，计划仍可继续使用。".into();
        plan.research.network_used = true;
        plan.research.fallback_to_model_knowledge = false;
        let mut research_md = "没有抓取到网上的信息\n模型知识调研".into();
        apply_research_context(&mut plan, &mut research_md, Some(&web));
        assert!(!plan.research.network_used);
        assert!(plan.research.fallback_to_model_knowledge);
        assert!(!plan.research.summary.contains("没有抓取到"));
        assert!(plan.research.summary.contains("未联网检索"));
        assert!(plan.research.summary.contains("计划仍可继续使用"));
        assert!(!research_md.contains("没有抓取到"));
        assert!(research_md.contains("未联网检索"));
    }

}
