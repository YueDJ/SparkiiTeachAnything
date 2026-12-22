use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

use crate::{agent_flow, cancel::CancelToken, coach, llm, state, verifier};

static PET_HIDDEN: AtomicBool = AtomicBool::new(false);

/// 一轮的呈现态缓存（短命、只在进程内存，不是学习状态，也不进日志）。
/// 防止同一轮被多个入口重复打模型：学习状态仍只以 md 日志为唯一真相。
static ROUND_CACHE: OnceLock<Mutex<Option<(String, Instant, RoundView)>>> = OnceLock::new();
const ROUND_TTL: Duration = Duration::from_secs(90);

fn round_cache() -> &'static Mutex<Option<(String, Instant, RoundView)>> {
    ROUND_CACHE.get_or_init(|| Mutex::new(None))
}
fn clear_round_cache() {
    if let Ok(mut g) = round_cache().lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- 提示预算 / 判后复盘运行时

/// 当前轮（同一方向、同一题）的提示与判后复盘状态。持久化到 `logs/pending/<方向>.json`，
/// 进程重启/导出导入后可恢复；学习真相仍只以每轮 md 日志为准。
#[derive(Clone)]
struct CoachRoundState {
    direction: String,
    item_index: usize,
    task: String,
    look_html: String,
    control: serde_json::Value,
    doc: serde_json::Value,
    look_degraded: bool,
    task_degraded: bool,
    degraded: bool,
    round_error: String,
    misconception_feed: String,
    round_kind: String,
    variant: String,
    variant_note: String,
    variant_prompt: String,
    /// D5：本轮应用的版本化脚手架策略（按当前地图项状态生成并随 pending 持久化）。
    policy: coach::ScaffoldPolicy,
    hints: Vec<coach::HintEntry>,
    submitted: bool,
    judged: Option<coach::JudgedRound>,
    feedback: Option<FeedbackView>,
    last_did: String,
    review: Option<coach::ReviewOutcome>,
}

static COACH_ROUND: OnceLock<Mutex<Option<CoachRoundState>>> = OnceLock::new();

fn coach_slot() -> &'static Mutex<Option<CoachRoundState>> {
    COACH_ROUND.get_or_init(|| Mutex::new(None))
}

/// 仅清进程内状态（切换方向等场景保留磁盘 pending，便于回到该方向恢复）。
fn reset_coach_memory() {
    if let Ok(mut g) = coach_slot().lock() {
        *g = None;
    }
}

/// 重置当前轮：清进程内状态并删除当前方向的 pending（下一题/新方向/删除/重命名/重画/导入）。
fn reset_coach() {
    reset_coach_memory();
    let active = state::current_direction();
    if !active.is_empty() {
        state::clear_pending(&active);
    }
}

fn hint_to_pending(h: &coach::HintEntry) -> state::PendingHint {
    state::PendingHint {
        level: h.level,
        text: h.text.clone(),
        source: h.source.clone(),
        offline: h.offline,
        leak_filtered: h.leak_filtered,
        degraded: h.offline || h.leak_filtered,
        error: String::new(),
    }
}

fn hint_from_pending(h: &state::PendingHint) -> coach::HintEntry {
    coach::HintEntry {
        level: h.level,
        text: h.text.clone(),
        source: h.source.clone(),
        offline: h.offline,
        leak_filtered: h.leak_filtered,
    }
}

fn judged_to_pending(j: &coach::JudgedRound) -> state::PendingJudged {
    state::PendingJudged {
        direction: j.direction.clone(),
        goal: j.goal.clone(),
        task: j.task.clone(),
        did: j.did.clone(),
        feedback: j.feedback.clone(),
        verdict: j.verdict.clone(),
        passed: j.passed,
        verifier: j.verifier.clone(),
        control: j.control.clone(),
        hint_count: j.hint_count,
    }
}

fn judged_from_pending(j: &state::PendingJudged) -> coach::JudgedRound {
    coach::JudgedRound {
        direction: j.direction.clone(),
        goal: j.goal.clone(),
        task: j.task.clone(),
        did: j.did.clone(),
        feedback: j.feedback.clone(),
        verdict: j.verdict.clone(),
        passed: j.passed,
        verifier: j.verifier.clone(),
        control: j.control.clone(),
        hint_count: j.hint_count,
    }
}

fn review_to_pending(r: &coach::ReviewOutcome) -> state::PendingReview {
    state::PendingReview {
        text: r.text.clone(),
        tokens: r.tokens,
        source: r.source.clone(),
        offline: r.offline,
        degraded: r.degraded,
        error: r.error.clone(),
    }
}

fn review_from_pending(r: &state::PendingReview) -> coach::ReviewOutcome {
    coach::ReviewOutcome {
        text: r.text.clone(),
        tokens: r.tokens,
        source: r.source.clone(),
        offline: r.offline,
        degraded: r.degraded,
        error: r.error.clone(),
    }
}

fn feedback_to_pending(f: &FeedbackView, did: &str) -> state::PendingFeedback {
    state::PendingFeedback {
        feedback: f.feedback.clone(),
        passed: f.passed,
        status: f.status.clone(),
        degraded: f.degraded,
        verifier: f.verifier.clone(),
        verdict: f.verdict.clone(),
        judge_failed: f.judge_failed,
        message: f.message.clone(),
        error: f.error.clone(),
        attribution: f.attribution.clone(),
        error_point: f.error_point.clone(),
        misconception: f.misconception.clone(),
        next_focus: f.next_focus.clone(),
        policy_version: f.policy_version.clone(),
        feedback_tier: f.feedback_tier.clone(),
        did: did.to_string(),
    }
}

fn feedback_from_pending(p: &state::PendingFeedback) -> FeedbackView {
    FeedbackView {
        feedback: p.feedback.clone(),
        passed: p.passed,
        left: 0,
        done: 0,
        total: 0,
        items: Vec::new(),
        status: p.status.clone(),
        degraded: p.degraded,
        verifier: p.verifier.clone(),
        verdict: p.verdict.clone(),
        judge_failed: p.judge_failed,
        message: p.message.clone(),
        error: p.error.clone(),
        attribution: p.attribution.clone(),
        error_point: p.error_point.clone(),
        misconception: p.misconception.clone(),
        next_focus: p.next_focus.clone(),
        policy_version: p.policy_version.clone(),
        feedback_tier: p.feedback_tier.clone(),
    }
}

fn snapshot_pending(s: &CoachRoundState) -> state::PendingRound {
    state::PendingRound {
        direction: s.direction.clone(),
        item_index: s.item_index,
        task: s.task.clone(),
        look_html: s.look_html.clone(),
        control: s.control.clone(),
        doc: s.doc.clone(),
        look_degraded: s.look_degraded,
        task_degraded: s.task_degraded,
        degraded: s.degraded,
        error: s.round_error.clone(),
        misconception_feed: s.misconception_feed.clone(),
        round_kind: s.round_kind.clone(),
        variant: s.variant.clone(),
        variant_note: s.variant_note.clone(),
        variant_prompt: s.variant_prompt.clone(),
        item_state: s.policy.item_state.clone(),
        policy_version: s.policy.version.clone(),
        hint_budget: s.policy.hint_budget,
        feedback_tier: s.policy.feedback_tier.clone(),
        hints: s.hints.iter().map(hint_to_pending).collect(),
        submitted: s.submitted,
        judged: s.judged.as_ref().map(judged_to_pending),
        feedback: s.feedback.as_ref().map(|f| feedback_to_pending(f, &s.last_did)),
        review: s.review.as_ref().map(review_to_pending),
        updated_at: String::new(),
    }
}

fn policy_from_pending(pr: &state::PendingRound) -> coach::ScaffoldPolicy {
    if !pr.policy_version.trim().is_empty() && pr.hint_budget > 0 {
        return coach::policy_from_persisted(&pr.policy_version, pr.hint_budget, &pr.item_state);
    }
    let st = if !pr.item_state.trim().is_empty() {
        pr.item_state.clone()
    } else {
        let log = state::parse_log(&pr.direction);
        log.items
            .get(pr.item_index)
            .map(|i| i.state.clone())
            .unwrap_or_else(|| " ".to_string())
    };
    coach::policy_for_state(&st)
}

fn state_from_pending(pr: &state::PendingRound) -> CoachRoundState {
    let policy = policy_from_pending(pr);
    let mut feedback = pr.feedback.as_ref().map(feedback_from_pending);
    if let Some(f) = feedback.as_mut() {
        if f.policy_version.trim().is_empty() {
            f.policy_version = policy.version.clone();
        }
        if f.feedback_tier.trim().is_empty() {
            f.feedback_tier = policy.feedback_tier.clone();
        }
    }
    let last_did = pr
        .feedback
        .as_ref()
        .map(|f| f.did.clone())
        .or_else(|| pr.judged.as_ref().map(|j| j.did.clone()))
        .unwrap_or_default();
    let mut doc = if pr.doc.is_object() {
        crate::artboard::normalize_doc(&pr.doc)
    } else {
        crate::artboard::from_legacy(
            &pr.look_html,
            &if pr.control.is_null() { serde_json::json!({"type":"text"}) } else { pr.control.clone() },
        )
    };
    if doc.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
        doc["task"] = serde_json::json!(pr.task.clone());
    }
    let mut ctrl = if pr.control.is_null() {
        serde_json::json!({"type": "text"})
    } else {
        pr.control.clone()
    };
    if ctrl.is_object() {
        ctrl["artboard_doc"] = doc.clone();
    }
    CoachRoundState {
        direction: pr.direction.clone(),
        item_index: pr.item_index,
        task: pr.task.clone(),
        look_html: pr.look_html.clone(),
        control: ctrl,
        doc,
        look_degraded: pr.look_degraded,
        task_degraded: pr.task_degraded,
        degraded: pr.degraded,
        round_error: pr.error.clone(),
        misconception_feed: pr.misconception_feed.clone(),
        round_kind: pr.round_kind.clone(),
        variant: pr.variant.clone(),
        variant_note: pr.variant_note.clone(),
        variant_prompt: pr.variant_prompt.clone(),
        policy,
        hints: pr.hints.iter().map(hint_from_pending).collect(),
        submitted: pr.submitted,
        judged: pr.judged.as_ref().map(judged_from_pending),
        feedback,
        last_did,
        review: pr.review.as_ref().map(review_from_pending),
    }
}

fn persist_coach_state(s: &CoachRoundState) {
    let pr = snapshot_pending(s);
    if let Err(e) = state::save_pending(&pr) {
        state::trace("coach.pending", false, 0, &e);
    }
}

/// 进程重启后按需从磁盘 pending 恢复当前轮（仅在内存无匹配题时）。
fn ensure_coach_loaded(direction: &str, task: &str) -> bool {
    {
        if let Ok(g) = coach_slot().lock() {
            if let Some(s) = g.as_ref() {
                if s.direction == direction && task_matches(&s.task, task) {
                    return true;
                }
            }
        }
    }
    if let Some(pr) = state::load_pending(direction) {
        if !pr.task.trim().is_empty() && task_matches(&pr.task, task) {
            let st = state_from_pending(&pr);
            if let Ok(mut g) = coach_slot().lock() {
                *g = Some(st);
            }
            return true;
        }
    }
    false
}

fn task_matches(stored: &str, arg: &str) -> bool {
    arg.trim().is_empty() || stored == arg.trim()
}

fn begin_coach_round_state(st: CoachRoundState) {
    if let Ok(mut g) = coach_slot().lock() {
        persist_coach_state(&st);
        *g = Some(st);
    }
}

fn begin_coach_round(direction: &str, task: &str) {
    begin_coach_round_state(CoachRoundState {
        direction: direction.to_string(),
        item_index: 0,
        task: task.trim().to_string(),
        look_html: String::new(),
        control: serde_json::json!({"type": "text"}),
        doc: serde_json::Value::Null,
        look_degraded: false,
        task_degraded: false,
        degraded: false,
        round_error: String::new(),
        misconception_feed: String::new(),
        round_kind: String::new(),
        variant: String::new(),
        variant_note: String::new(),
        variant_prompt: String::new(),
        policy: coach::policy_for_state(" "),
        hints: Vec::new(),
        submitted: false,
        judged: None,
        feedback: None,
        last_did: String::new(),
        review: None,
    });
}

fn begin_coach_round_from_view(direction: &str, item_index: usize, view: &RoundView) {
    let policy = coach::policy_from_persisted(&view.policy_version, view.hint_max, &view.item_state);
    begin_coach_round_state(CoachRoundState {
        direction: direction.to_string(),
        item_index,
        task: view.task.trim().to_string(),
        look_html: view.look_html.clone(),
        control: view.control.clone(),
        doc: view.doc.clone(),
        look_degraded: view.look_degraded,
        task_degraded: view.task_degraded,
        degraded: view.degraded,
        round_error: view.error.clone(),
        misconception_feed: view.misconception_feed.clone(),
        round_kind: view.round_kind.clone(),
        variant: view.variant.clone(),
        variant_note: view.variant_note.clone(),
        variant_prompt: view.variant_prompt.clone(),
        policy,
        hints: Vec::new(),
        submitted: false,
        judged: None,
        feedback: None,
        last_did: String::new(),
        review: None,
    });
}

/// 取当前轮可见的提示预算与已给提示（供 RoundView 回传 UI）：(hints, used, remaining, max, submitted, policy_version)。
fn coach_hint_view(direction: &str, task: &str) -> (Vec<coach::HintEntry>, u32, u32, u32, bool, String) {
    if let Ok(g) = coach_slot().lock() {
        if let Some(s) = g.as_ref() {
            if s.direction == direction && task_matches(&s.task, task) {
                let b = coach::hint_budget_for(&s.policy, s.hints.len() as u32, s.submitted);
                return (
                    s.hints.clone(),
                    b.used,
                    b.remaining,
                    b.max,
                    s.submitted,
                    s.policy.version.clone(),
                );
            }
        }
    }
    if ensure_coach_loaded(direction, task) {
        return coach_hint_view(direction, task);
    }
    (
        Vec::new(),
        0,
        coach::DEFAULT_HINT_BUDGET,
        coach::DEFAULT_HINT_BUDGET,
        false,
        coach::SCAFFOLD_POLICY_VERSION.to_string(),
    )
}

fn coach_hint_snapshot(
    direction: &str,
    task: &str,
) -> Result<(Vec<coach::HintEntry>, bool, String, coach::ScaffoldPolicy), String> {
    ensure_coach_loaded(direction, task);
    let g = coach_slot().lock().map_err(|_| "提示状态锁定失败".to_string())?;
    let s = g
        .as_ref()
        .filter(|s| s.direction == direction && task_matches(&s.task, task))
        .ok_or_else(|| "当前没有可提示的题目，请先加载题目".to_string())?;
    Ok((s.hints.clone(), s.submitted, s.task.clone(), s.policy.clone()))
}

fn coach_hints_for(direction: &str, task: &str) -> Vec<coach::HintEntry> {
    ensure_coach_loaded(direction, task);
    if let Ok(g) = coach_slot().lock() {
        if let Some(s) = g.as_ref() {
            if s.direction == direction && task_matches(&s.task, task) {
                return s.hints.clone();
            }
        }
    }
    Vec::new()
}

fn coach_round_hints(entries: &[coach::HintEntry]) -> Vec<state::RoundHint> {
    entries
        .iter()
        .map(|h| state::RoundHint {
            level: h.level,
            text: h.text.clone(),
            source: h.source.clone(),
        })
        .collect()
}

fn record_coach_hint(
    direction: &str,
    task: &str,
    level: u32,
    entry: coach::HintEntry,
) -> Result<coach::HintBudget, String> {
    ensure_coach_loaded(direction, task);
    let mut g = coach_slot().lock().map_err(|_| "提示状态锁定失败".to_string())?;
    let s = g
        .as_mut()
        .filter(|s| s.direction == direction && task_matches(&s.task, task))
        .ok_or_else(|| "题目已变化，请重新加载后再试".to_string())?;
    coach::validate_hint_request_for(&s.policy, level, &s.hints, s.submitted)?;
    s.hints.push(entry);
    let budget = coach::hint_budget_for(&s.policy, s.hints.len() as u32, s.submitted);
    let snapshot = snapshot_pending(s);
    drop(g);
    if let Err(e) = state::save_pending(&snapshot) {
        state::trace("coach.pending", false, 0, &e);
    }
    Ok(budget)
}

fn mark_coach_submitted_attempt(direction: &str, task: &str, did: &str) {
    ensure_coach_loaded(direction, task);
    let snapshot = if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, task) {
                s.submitted = true;
                s.last_did = did.trim().to_string();
                s.judged = None;
                s.feedback = None;
                s.review = None;
                Some(snapshot_pending(s))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    if let Some(snapshot) = snapshot {
        let _ = state::save_pending(&snapshot);
    }
}

fn mark_coach_judged(direction: &str, judged: coach::JudgedRound) {
    ensure_coach_loaded(direction, &judged.task);
    let snapshot = if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, &judged.task) {
                s.submitted = true;
                s.last_did = judged.did.clone();
                s.judged = Some(judged);
                s.feedback = None;
                s.review = None;
                Some(snapshot_pending(s))
            } else {
                let hints = s.hints.clone();
                let st = CoachRoundState {
                    direction: direction.to_string(),
                    item_index: s.item_index,
                    task: judged.task.clone(),
                    look_html: s.look_html.clone(),
                    control: s.control.clone(),
                    doc: s.doc.clone(),
                    look_degraded: s.look_degraded,
                    task_degraded: s.task_degraded,
                    degraded: s.degraded,
                    round_error: s.round_error.clone(),
                    misconception_feed: s.misconception_feed.clone(),
                    round_kind: s.round_kind.clone(),
                    variant: s.variant.clone(),
                    variant_note: s.variant_note.clone(),
                    variant_prompt: s.variant_prompt.clone(),
                    policy: s.policy.clone(),
                    hints,
                    submitted: true,
                    last_did: judged.did.clone(),
                    judged: Some(judged),
                    feedback: None,
                    review: None,
                };
                let snap = snapshot_pending(&st);
                *g = Some(st);
                Some(snap)
            }
        } else {
            None
        }
    } else {
        None
    };
    if let Some(snapshot) = snapshot {
        let _ = state::save_pending(&snapshot);
    }
}

fn store_coach_feedback_view(direction: &str, task: &str, did: &str, view: &FeedbackView) {
    ensure_coach_loaded(direction, task);
    let snapshot = if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, task) {
                s.last_did = did.trim().to_string();
                s.feedback = Some(view.clone());
                Some(snapshot_pending(s))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    if let Some(snapshot) = snapshot {
        let _ = state::save_pending(&snapshot);
    }
}

fn coach_review_snapshot(
    direction: &str,
    task: &str,
) -> Result<(coach::JudgedRound, Option<coach::ReviewOutcome>), String> {
    ensure_coach_loaded(direction, task);
    let g = coach_slot().lock().map_err(|_| "复盘状态锁定失败".to_string())?;
    let s = g
        .as_ref()
        .filter(|s| s.direction == direction && task_matches(&s.task, task));
    let Some(s) = s else {
        return Err(coach::validate_review_ready(false).unwrap_err());
    };
    coach::validate_review_ready(s.judged.is_some())?;
    Ok((s.judged.clone().unwrap(), s.review.clone()))
}

fn store_coach_review(direction: &str, task: &str, out: coach::ReviewOutcome) {
    ensure_coach_loaded(direction, task);
    let snapshot = if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, task) {
                s.review = Some(out);
                Some(snapshot_pending(s))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    if let Some(snapshot) = snapshot {
        let _ = state::save_pending(&snapshot);
    }
}

/// D4/D5：读取当前轮的地图项/变式元数据与策略（供提交时写 md 与判定简洁度）。
fn coach_round_meta(
    direction: &str,
    task: &str,
) -> (Option<usize>, String, String, String, String, Option<coach::ScaffoldPolicy>) {
    if let Ok(g) = coach_slot().lock() {
        if let Some(s) = g.as_ref() {
            if s.direction == direction && task_matches(&s.task, task) {
                return (
                    Some(s.item_index),
                    s.round_kind.clone(),
                    s.variant.clone(),
                    s.variant_note.clone(),
                    s.variant_prompt.clone(),
                    Some(s.policy.clone()),
                );
            }
        }
    }
    if let Some(pr) = state::load_pending(direction) {
        if task_matches(&pr.task, task) {
            let policy = policy_from_pending(&pr);
            return (
                Some(pr.item_index),
                pr.round_kind,
                pr.variant,
                pr.variant_note,
                pr.variant_prompt,
                Some(policy),
            );
        }
    }
    (None, String::new(), String::new(), String::new(), String::new(), None)
}

fn review_view(out: &coach::ReviewOutcome) -> ReviewView {
    ReviewView {
        text: out.text.clone(),
        source: out.source.clone(),
        offline: out.offline,
        degraded: out.degraded,
        error: out.error.clone(),
        prompt_version: llm::PROMPT_VERSION_REVIEW.to_string(),
        regenerated: false,
        kept_previous: false,
        regenerate_error: String::new(),
    }
}
// ---------------------------------------------------------------- 在途请求 / 取消

struct Inflight {
    token: CancelToken,
}

static INFLIGHT: OnceLock<Mutex<Option<Inflight>>> = OnceLock::new();
fn inflight_slot() -> &'static Mutex<Option<Inflight>> {
    INFLIGHT.get_or_init(|| Mutex::new(None))
}

/// 开始一个新请求：取消上一笔在途请求（新请求 / 超时由 llm 内部处理）。
fn begin_request(_kind: &str) -> CancelToken {
    let token = CancelToken::new();
    if let Ok(mut g) = inflight_slot().lock() {
        if let Some(old) = g.take() {
            old.token.cancel();
        }
        *g = Some(Inflight {
            token: token.clone(),
        });
    }
    token
}

fn end_request(token: &CancelToken) {
    if let Ok(mut g) = inflight_slot().lock() {
        if let Some(cur) = g.as_ref() {
            if cur.token.same(token) {
                *g = None;
            }
        }
    }
}

/// 取消当前在途请求；切方向、关窗、新请求、用户点取消都会走到这里。
pub fn cancel_inflight() -> bool {
    if let Ok(mut g) = inflight_slot().lock() {
        if let Some(cur) = g.take() {
            cur.token.cancel();
            return true;
        }
    }
    false
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_request() -> bool {
    cancel_inflight()
}

#[derive(Serialize)]
pub struct StateView {
    pub has_direction: bool,
    pub active: String,
    pub goal: String,
    pub directions: Vec<state::Direction>,
    pub items: Vec<state::MapItem>,
    pub recent: Vec<String>,
    pub rounds: Vec<state::RoundRecord>,
    /// 该方向错因本（聚合 + 手改覆盖）
    pub notebook: Vec<state::NotebookEntry>,
    /// D2 遗留修复：已移除的错因标签（可恢复）
    pub removed_misconceptions: Vec<String>,
    /// 当前具体错点（最近 5 条）
    pub current_error_points: Vec<state::NotebookErrorPoint>,
    /// D3 打开方向时的「上次卡点 + 当前进度」一句话（派生自真实 md 日志）
    pub context: state::DirectionContext,
    /// D3 已保存的阶段复盘（独立 reviews 文件；None 表示尚未生成）
    pub report: Option<crate::report::ReportView>,
    pub done: u32,
    pub total: u32,
    pub last_note: String,
    pub has_key: bool,
    pub offline: bool,
    pub provider_name: String,
    /// 当前 provider 是否为本地端点（无需密钥也可用）
    pub local_endpoint: bool,
    pub needs_onboarding: bool,
}

#[derive(Serialize)]
pub struct ClarifyView {
    pub goal: String,
    pub reply: String,
    pub sections: Vec<String>,
    pub map: Vec<String>,
    pub suggested_name: String,
    pub degraded: bool,
    pub error: String,
    /// 本地校验改写非练习地图项时的说明
    pub map_note: String,
}

#[derive(Serialize, Clone)]
pub struct RoundView {
    pub active: String,
    pub goal: String,
    pub look_html: String,
    pub doc: serde_json::Value,
    pub task: String,
    pub control: serde_json::Value,
    pub items: Vec<state::MapItem>,
    pub done: u32,
    pub total: u32,
    pub recent: Vec<String>,
    pub no_more: bool,
    pub look_degraded: bool,
    pub task_degraded: bool,
    pub degraded: bool,
    pub error: String,
    /// 本轮提示预算（由 Rust 本地脚手架策略硬控：未学/在学 2 级，已通过 1 级）
    pub hint_max: u32,
    pub hint_used: u32,
    pub hint_remaining: u32,
    pub hint_submitted: bool,
    pub hints: Vec<coach::HintEntry>,
    /// D5：本轮应用的策略版本、地图项状态与反馈简洁度分档
    pub policy_version: String,
    pub item_state: String,
    pub feedback_tier: String,
    /// 本轮出题已带入的方向错因摘要（feed-forward；空表示无）。
    pub misconception_feed: String,
    /// D4：轮次类型："" / retry-variant（再练 · 变式）/ consolidation-variant（巩固 · 变式）
    pub round_kind: String,
    /// D4：变式生成状态："" / model / retried / fallback
    pub variant: String,
    /// D4：变式透明度说明（重试/兜底）
    pub variant_note: String,
    /// D4：变式题面提示词版本
    pub variant_prompt: String,
    /// D4：本轮选中的地图项下标
    pub item_index: usize,
    /// D1 遗留修复：重启后恢复的已提交点评/作答/复盘（未提交时为 None）。
    pub resumed_feedback: Option<FeedbackView>,
    pub resumed_did: String,
    pub resumed_review: Option<ReviewView>,
}

#[derive(Serialize)]
pub struct HintView {
    pub level: u32,
    pub text: String,
    /// model / offline / filtered
    pub source: String,
    pub offline: bool,
    pub leak_filtered: bool,
    pub degraded: bool,
    pub error: String,
    pub used: u32,
    pub max: u32,
    pub remaining: u32,
    pub prompt_version: String,
    /// D5：本地策略版本（模型/UI 无权改预算）
    pub policy_version: String,
}

#[derive(Serialize, Clone)]
pub struct ReviewView {
    pub text: String,
    /// model / offline
    pub source: String,
    pub offline: bool,
    pub degraded: bool,
    pub error: String,
    pub prompt_version: String,
    /// 重新生成成功
    pub regenerated: bool,
    /// 重新生成失败/离线时保留了上一版
    pub kept_previous: bool,
    pub regenerate_error: String,
}

#[derive(Serialize, Clone)]
pub struct FeedbackView {
    pub feedback: String,
    pub passed: bool,
    pub left: u32,
    pub done: u32,
    pub total: u32,
    pub items: Vec<state::MapItem>,
    /// ok / offline / judge_failed
    pub status: String,
    pub degraded: bool,
    pub verifier: String,
    pub verdict: String,
    pub judge_failed: bool,
    pub message: String,
    pub error: String,
    /// structured / unavailable / offline / ""
    pub attribution: String,
    pub error_point: String,
    pub misconception: String,
    pub next_focus: String,
    /// D5：点评使用的策略版本与简洁度分档（standard / concise）
    pub policy_version: String,
    pub feedback_tier: String,
}

#[derive(Serialize, Clone)]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub quality_model: String,
    pub has_key: bool,
    pub local_endpoint: bool,
    pub provider: String,
    pub active: bool,
}

#[derive(Serialize)]
pub struct SystemView {
    pub directions: Vec<state::Direction>,
    pub active: String,
    pub total_tokens: u64,
    pub calls: u64,
    pub month_tokens: u64,
    pub month: String,
    pub model: String,
    pub base_url: String,
    pub has_key: bool,
    pub logs_path: String,
    pub pet_hidden: bool,
    pub quality_model: String,
    pub quality_model_hint: String,
    pub provider: String,
    pub providers: Vec<ProviderView>,
    pub active_provider_id: String,
    pub onboarding_done: bool,
    pub offline: bool,
    pub local_endpoint: bool,
}

#[derive(Serialize)]
pub struct PingView {
    pub ok: bool,
    pub message: String,
    pub ms: u64,
    pub main_ok: bool,
    pub quality_ok: bool,
    pub main_message: String,
    pub quality_message: String,
}

#[derive(Serialize)]
pub struct ExportView {
    pub ok: bool,
    pub path: String,
    pub message: String,
}

#[derive(Serialize)]
pub struct ImportPreviewView {
    pub path: String,
    pub exported_at: String,
    pub direction_count: usize,
    pub round_count: usize,
    pub report_count: usize,
    pub pending_count: usize,
    pub directions: Vec<String>,
    pub replace_directions: Vec<String>,
    pub new_directions: Vec<String>,
    pub will_replace_existing: bool,
}

#[derive(Serialize)]
pub struct ImportResultView {
    #[serde(flatten)]
    pub state: StateView,
    pub backup_path: String,
    pub message: String,
    pub direction_count: usize,
    pub round_count: usize,
    pub report_count: usize,
    pub replaced_directions: Vec<String>,
    pub added_directions: Vec<String>,
}

fn provider_of(base: &str) -> String {
    state::provider_name(base)
}

fn counts(items: &[state::MapItem]) -> (u32, u32) {
    (
        items.iter().filter(|i| i.state == "x").count() as u32,
        items.len() as u32,
    )
}

fn notebook_target(direction: Option<String>) -> Result<String, String> {
    let name = direction
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(state::current_direction);
    if name.is_empty() {
        Err("还没有方向".into())
    } else {
        Ok(name)
    }
}

fn state_view() -> StateView {
    let active = state::current_direction();
    let directions = state::list_directions();
    let s = state::settings();
    let online = s.online();
    let local_endpoint = s.active_provider().map(|p| p.is_local()).unwrap_or(false);
    let provider_name = s
        .active_provider()
        .map(|p| p.kind())
        .unwrap_or_else(|| provider_of(state::DEFAULT_BASE_URL));
    let needs_onboarding = !s.onboarding_done;
    if active.is_empty() {
        return StateView {
            has_direction: false,
            active: String::new(),
            goal: String::new(),
            directions,
            items: Vec::new(),
            recent: Vec::new(),
            rounds: Vec::new(),
            notebook: Vec::new(),
            removed_misconceptions: Vec::new(),
            current_error_points: Vec::new(),
            context: state::DirectionContext::default(),
            report: None,
            done: 0,
            total: 0,
            last_note: String::new(),
            has_key: online,
            offline: !online,
            provider_name,
            local_endpoint,
            needs_onboarding,
        };
    }
    let log = state::parse_log(&active);
    let (done, total) = counts(&log.items);
    let notebook = state::notebook_entries(&active);
    let removed_misconceptions = state::removed_misconceptions(&active);
    let current_error_points = state::current_error_points(&active);
    let context = state::direction_context(&active);
    let report = crate::report::load_report(&active);
    StateView {
        has_direction: true,
        active,
        goal: log.goal,
        directions,
        items: log.items,
        recent: log.recent,
        rounds: log.rounds,
        notebook,
        removed_misconceptions,
        current_error_points,
        context,
        report,
        done,
        total,
        last_note: log.last_note,
        has_key: online,
        offline: !online,
        provider_name,
        local_endpoint,
        needs_onboarding,
    }
}

fn provider_views(s: &state::Settings) -> Vec<ProviderView> {
    let active = s
        .active_provider()
        .map(|p| p.id.clone())
        .unwrap_or_default();
    s.providers
        .iter()
        .map(|p| ProviderView {
            id: p.id.clone(),
            name: p.name.clone(),
            base_url: p.base_url.clone(),
            model: p.model.clone(),
            quality_model: p.quality_model.clone(),
            has_key: p.has_key(),
            local_endpoint: p.is_local(),
            provider: p.kind(),
            active: p.id == active,
        })
        .collect()
}

fn system_view() -> SystemView {
    let s = state::settings();
    let u = state::usage();
    let active_p = s.active_provider();
    let model = active_p
        .map(|p| p.model.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| state::DEFAULT_MODEL.to_string());
    let base_url = active_p
        .map(|p| p.base_url.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| state::DEFAULT_BASE_URL.to_string());
    let quality_model = active_p
        .map(|p| p.quality_model.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| model.clone());
    let online = s.online();
    let local_endpoint = active_p.map(|p| p.is_local()).unwrap_or(false);
    SystemView {
        directions: state::list_directions(),
        active: s.active.clone(),
        total_tokens: u.total_tokens,
        calls: u.calls,
        month_tokens: u.month_tokens,
        month: u.month,
        model,
        base_url: base_url.clone(),
        has_key: online,
        logs_path: state::logs_dir().to_string_lossy().to_string(),
        pet_hidden: PET_HIDDEN.load(Ordering::Relaxed),
        quality_model,
        quality_model_hint: state::QUALITY_MODEL_HINT.to_string(),
        provider: state::provider_name(&base_url),
        providers: provider_views(&s),
        active_provider_id: s.active_provider().map(|p| p.id.clone()).unwrap_or_default(),
        onboarding_done: s.onboarding_done,
        offline: !online,
        local_endpoint,
    }
}

fn emit_view(app: &tauri::AppHandle, v: &str) {
    let _ = app.emit("forge-view", v.to_string());
}

/// 让画布知道后台正在算哪一段，而不是对着一个不动的小框发呆。
fn emit_phase(app: &tauri::AppHandle, p: &str) {
    let _ = app.emit("forge-phase", p.to_string());
}

/// 菜单窗口 show 时主动推送刷新事件（不依赖 WebView focus/visibilitychange 的时序）。
pub const MENU_REFRESH_EVENT: &str = "forge-menu-refresh";
fn emit_menu_refresh(app: &tauri::AppHandle, label: &str) {
    let _ = app.emit(MENU_REFRESH_EVENT, label.to_string());
}

#[tauri::command(rename_all = "snake_case")]
pub fn get_state() -> StateView {
    state_view()
}

fn effective_provider(s: &state::Settings) -> state::ProviderConfig {
    s.active_provider()
        .cloned()
        .unwrap_or_else(|| state::ProviderConfig {
            id: String::new(),
            name: "离线".into(),
            base_url: state::DEFAULT_BASE_URL.into(),
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::DEFAULT_MODEL.into(),
            api_key: String::new(),
        })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clarify(app: tauri::AppHandle, text: String) -> Result<ClarifyView, String> {
    emit_phase(&app, "译文");
    let token = begin_request("clarify");
    let s = state::settings();
    let p = effective_provider(&s);
    let res = llm::clarify_cancellable(&text, &p, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    match res {
        Ok(r) => {
            if r.tokens > 0 {
                state::add_usage(r.tokens);
            }
            Ok(ClarifyView {
                suggested_name: r.clarify.suggested_name,
                goal: r.clarify.goal,
                reply: r.clarify.reply,
                sections: r.clarify.sections,
                map: r.clarify.map,
                degraded: r.degraded,
                error: r.error,
                map_note: r.map_note,
            })
        }
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_direction(name: String, goal: String, map: Vec<String>) -> Result<StateView, String> {
    if name.trim().is_empty() {
        return Err("方向名不能为空".into());
    }
    cancel_inflight();
    let prev = state::current_direction();
    state::ensure_direction(&name, &goal, &map)?;
    if !prev.is_empty() && prev != name {
        state::clear_pending(&prev);
    }
    state::clear_pending(&name);
    state::clear_agent(&name);
    state::set_current(&name);
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_round(app: tauri::AppHandle, fresh: Option<bool>) -> Result<RoundView, String> {
    emit_phase(&app, "板书 · 题");
    let token = begin_request("get_round");
    let r = get_round_impl(&token, fresh.unwrap_or(false)).await;
    end_request(&token);
    emit_phase(&app, "");
    match r {
        Err(e) if e == "已取消" => Err(e),
        other => other,
    }
}

async fn get_round_impl(token: &CancelToken, fresh: bool) -> Result<RoundView, String> {
    let active = state::current_direction();
    if active.is_empty() {
        return Err("还没有方向".into());
    }
    if fresh {
        state::clear_pending(&active);
        reset_coach();
        clear_round_cache();
    }
    let log = state::parse_log(&active);
    let (done, total) = counts(&log.items);
    let empty = RoundView {
        active: active.clone(),
        goal: log.goal.clone(),
        look_html: String::new(),
        doc: serde_json::Value::Null,
        task: String::new(),
        control: serde_json::json!({"type":"text"}),
        items: log.items.clone(),
        done,
        total,
        recent: log.recent.clone(),
        no_more: true,
        look_degraded: false,
        task_degraded: false,
        degraded: false,
        error: String::new(),
        hint_max: coach::DEFAULT_HINT_BUDGET,
        hint_used: 0,
        hint_remaining: 0,
        hint_submitted: true,
        hints: Vec::new(),
        policy_version: coach::SCAFFOLD_POLICY_VERSION.to_string(),
        item_state: " ".into(),
        feedback_tier: coach::FEEDBACK_TIER_STANDARD.to_string(),
        misconception_feed: String::new(),
        round_kind: String::new(),
        variant: String::new(),
        variant_note: String::new(),
        variant_prompt: String::new(),
        item_index: 0,
        resumed_feedback: None,
        resumed_did: String::new(),
        resumed_review: None,
    };
    let selection = match state::select_next_round(&log) {
        Some(v) => v,
        None => {
            state::clear_pending(&active);
            reset_coach();
            return Ok(empty);
        }
    };
    let idx = selection.index;
    let item = selection.text.clone();
    let key = format!("{}:{}", active, idx);
    // D1 遗留修复：优先恢复同一未完成题目的持久化 pending（题目快照 + 提示/提交/复盘状态）。
    if let Some(pr) = state::load_pending(&active) {
        if pr.item_index != idx || pr.task.trim().is_empty() {
            state::clear_pending(&active);
            reset_coach();
            clear_round_cache();
        } else {
            let st = state_from_pending(&pr);
            let policy = st.policy.clone();
            if let Ok(mut g) = coach_slot().lock() {
                *g = Some(st);
            }
            let (hints, used, remaining, max_budget, submitted, pv) =
                coach_hint_view(&active, &pr.task);
            let mut resumed_feedback = pr.feedback.as_ref().map(feedback_from_pending);
            if let Some(f) = resumed_feedback.as_mut() {
                let (left, done2, total2) = feedback_counts(&log.items);
                f.left = left;
                f.done = done2;
                f.total = total2;
                f.items = log.items.clone();
                if f.policy_version.trim().is_empty() {
                    f.policy_version = policy.version.clone();
                }
                if f.feedback_tier.trim().is_empty() {
                    f.feedback_tier = policy.feedback_tier.clone();
                }
            }
            let resumed_did = pr
                .feedback
                .as_ref()
                .map(|f| f.did.clone())
                .or_else(|| pr.judged.as_ref().map(|j| j.did.clone()))
                .unwrap_or_default();
            let resumed_review = pr.review.as_ref().map(|r| review_view(&review_from_pending(r)));
            let restored_doc = {
                let st_doc = coach_slot()
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|x| x.doc.clone()))
                    .unwrap_or(serde_json::Value::Null);
                if st_doc.is_object() { st_doc } else { serde_json::Value::Null }
            };
            let mut restored_ctrl = if pr.control.is_null() {
                serde_json::json!({"type":"text"})
            } else {
                pr.control.clone()
            };
            if restored_doc.is_object() && restored_ctrl.is_object() {
                restored_ctrl["artboard_doc"] = restored_doc.clone();
            }
            let out = RoundView {
                active: active.clone(),
                goal: log.goal.clone(),
                look_html: pr.look_html.clone(),
                doc: restored_doc,
                task: pr.task.clone(),
                control: restored_ctrl,
                items: log.items.clone(),
                done,
                total,
                recent: log.recent.clone(),
                no_more: false,
                look_degraded: pr.look_degraded,
                task_degraded: pr.task_degraded,
                degraded: pr.degraded,
                error: pr.error.clone(),
                hint_max: max_budget,
                hint_used: used,
                hint_remaining: remaining,
                hint_submitted: submitted,
                hints,
                policy_version: pv,
                item_state: policy.item_state.clone(),
                feedback_tier: policy.feedback_tier.clone(),
                misconception_feed: pr.misconception_feed.clone(),
                round_kind: pr.round_kind.clone(),
                variant: pr.variant.clone(),
                variant_note: pr.variant_note.clone(),
                variant_prompt: pr.variant_prompt.clone(),
                item_index: pr.item_index,
                resumed_feedback,
                resumed_did,
                resumed_review,
            };
            if let Ok(mut g) = round_cache().lock() {
                *g = Some((key, Instant::now(), out.clone()));
            }
            if submitted || !out.hints.is_empty() {
                state::trace_call("round.pending", 0, 0, "", "", "ok", "");
            }
            return Ok(out);
        }
    }
    if let Ok(g) = round_cache().lock() {
        if let Some((k, t, v)) = g.as_ref() {
            if *k == key && t.elapsed() < ROUND_TTL {
                state::trace_call("round.cache", 0, 0, "", "", "ok", "");
                let mut out = v.clone();
                let (hints, used, remaining, max_budget, submitted, pv) =
                    coach_hint_view(&active, &out.task);
                out.hints = hints;
                out.hint_used = used;
                out.hint_remaining = remaining;
                out.hint_max = max_budget;
                out.hint_submitted = submitted;
                out.policy_version = pv;
                return Ok(out);
            }
        }
    }
    let s = state::settings();
    let p = effective_provider(&s);
    let feed = state::misconception_feed(&active);
    let prev_round = state::previous_round_for_item(&log, idx, &item);
    let variant_input = if selection.kind.is_empty() {
        None
    } else {
        Some(llm::VariantInput {
            kind: selection.kind.clone(),
            previous_task: prev_round
                .map(|r| r.task.clone())
                .unwrap_or_else(|| item.clone()),
            previous_did: prev_round.map(|r| r.did.clone()).unwrap_or_default(),
            previous_control: prev_round
                .map(|r| r.control_summary.clone())
                .unwrap_or_default(),
        })
    };
    let eval_doc_path = std::env::var("FORGE_PI_EVAL_DOC").unwrap_or_default();
    let r = if !eval_doc_path.trim().is_empty() {
        // Phase F experiment-only hook: consume a pre-generated ArtboardDoc
        // (external Pi agent loop) through the same deterministic acceptance path.
        llm::accept_eval_doc(&eval_doc_path, &active, &log.goal, &item, &p)
            .map_err(|e| e.to_string())?
    } else {
        llm::make_round_cancellable_with_variant_dir(
            &active,
            &log.goal,
            &item,
            &log.recent.join("\n"),
            &feed,
            variant_input.as_ref(),
            &p,
            token,
        )
        .await
        .map_err(|e| e.to_string())?
    };
    if r.tokens > 0 {
        state::add_usage(r.tokens);
    }
    let degraded = r.degraded();
    let item_state = log
        .items
        .get(idx)
        .map(|i| i.state.as_str())
        .unwrap_or(" ");
    let policy = coach::policy_for_state(item_state);
    let view = RoundView {
        active,
        goal: log.goal,
        look_html: r.spec.look_html,
        doc: r.spec.doc.clone(),
        task: r.spec.task,
        control: r.spec.control,
        items: log.items,
        done,
        total,
        recent: log.recent,
        no_more: false,
        look_degraded: r.look_degraded,
        task_degraded: r.task_degraded,
        degraded,
        error: r.error,
        hint_max: policy.hint_budget,
        hint_used: 0,
        hint_remaining: policy.hint_budget,
        hint_submitted: false,
        hints: Vec::new(),
        policy_version: policy.version.clone(),
        item_state: policy.item_state.clone(),
        feedback_tier: policy.feedback_tier.clone(),
        misconception_feed: feed,
        round_kind: selection.kind.clone(),
        variant: r.variant,
        variant_note: r.variant_note,
        variant_prompt: if selection.kind.is_empty() {
            String::new()
        } else {
            llm::PROMPT_VERSION_TASK.to_string()
        },
        item_index: idx,
        resumed_feedback: None,
        resumed_did: String::new(),
        resumed_review: None,
    };
    begin_coach_round_from_view(&view.active, idx, &view);
    if let Ok(mut g) = round_cache().lock() {
        *g = Some((key, Instant::now(), view.clone()));
    }
    Ok(view)
}
fn merge_doc_into_control(
    control: Option<serde_json::Value>,
    doc: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    match (control, doc) {
        (Some(c), Some(d)) if d.is_object() => {
            let mut c = if c.is_object() { c } else { serde_json::json!({"type":"text"}) };
            c["artboard_doc"] = crate::artboard::normalize_doc(&d);
            Some(c)
        }
        (None, Some(d)) if d.is_object() => {
            let doc = crate::artboard::normalize_doc(&d);
            Some(crate::artboard::legacy_control(&doc))
        }
        (Some(c), _) => Some(c),
        (None, Some(_)) | (None, None) => None,
    }
}

fn cached_control(active: &str, task: &str) -> Option<serde_json::Value> {
    if let Ok(g) = round_cache().lock() {
        if let Some((k, _, v)) = g.as_ref() {
            if k.starts_with(&format!("{}:", active)) && (task.trim().is_empty() || v.task == task) {
                return Some(v.control.clone());
            }
        }
    }
    if let Some(pr) = state::load_pending(active) {
        if !pr.control.is_null() && (task.trim().is_empty() || pr.task == task.trim()) {
            let mut c = pr.control;
            if pr.doc.is_object() && c.is_object() {
                c["artboard_doc"] = pr.doc;
            }
            return Some(c);
        }
    }
    None
}

fn summary_for_control(control: &serde_json::Value) -> String {
    if let Some(doc) = crate::artboard::doc_from_control(control) {
        crate::artboard::doc_summary(&doc)
    } else {
        state::control_summary(control)
    }
}

fn feedback_counts(items: &[state::MapItem]) -> (u32, u32, u32) {
    let (done, total) = counts(items);
    (total.saturating_sub(done), done, total)
}

fn attr_from_judge(j: &llm::Judge) -> state::RoundAttribution {
    if j.attribution == llm::ATTRIBUTION_STRUCTURED {
        state::RoundAttribution {
            status: "structured".into(),
            error_point: j.error_point.clone(),
            misconception: j.misconception.clone(),
            next_focus: j.next_focus.clone(),
        }
    } else {
        state::RoundAttribution {
            status: "unavailable".into(),
            ..Default::default()
        }
    }
}

fn offline_attribution() -> state::RoundAttribution {
    state::RoundAttribution {
        status: "offline".into(),
        ..Default::default()
    }
}

fn finish_feedback(mut view: FeedbackView, attr: &state::RoundAttribution) -> FeedbackView {
    view.attribution = attr.status.clone();
    view.error_point = attr.error_point.clone();
    view.misconception = attr.misconception.clone();
    view.next_focus = attr.next_focus.clone();
    view
}

pub(crate) async fn submit_core(
    active: &str,
    task: &str,
    did: &str,
    self_note: &str,
    control: Option<serde_json::Value>,
    token: &CancelToken,
) -> Result<FeedbackView, String> {
    let res = submit_core_inner(active, task, did, self_note, control, token).await;
    if let Ok(view) = res.as_ref() {
        store_coach_feedback_view(active, task, did, view);
    }
    res
}

async fn submit_core_inner(
    active: &str,
    task: &str,
    did: &str,
    self_note: &str,
    control: Option<serde_json::Value>,
    token: &CancelToken,
) -> Result<FeedbackView, String> {
    ensure_coach_loaded(active, task);
    if active.is_empty() || did.trim().is_empty() {
        return Err("还没提交尝试".into());
    }
    let log = state::parse_log(active);
    let hint_entries = coach_hints_for(active, task);
    let hints_state = coach_round_hints(&hint_entries);
    let hint_count = hint_entries.len() as u32;
    let items_before = log.items.clone();
    let (left, done, total) = feedback_counts(&items_before);
    let s = state::settings();
    let provider = s.active_provider().cloned();
    let offline = !s.online() || provider.is_none();
    let control = control.or_else(|| cached_control(active, task));
    let local = control
        .as_ref()
        .and_then(|c| verifier::verify(c, did));
    let (coach_idx, round_kind, variant_status, _variant_note, variant_prompt, coach_policy) =
        coach_round_meta(active, task);
    let next_idx = coach_idx.or_else(|| state::next_item(active).map(|(i, _)| i));
    let policy = coach_policy.unwrap_or_else(|| {
        let st = next_idx
            .and_then(|i| items_before.get(i))
            .map(|i| i.state.as_str())
            .unwrap_or(" ");
        coach::policy_for_state(st)
    });
    let feedback_style = policy.feedback_style();
    let trace_policy_note = format!(
        "policy={};tier={};budget={}",
        policy.version, policy.feedback_tier, policy.hint_budget
    );
    let item_text = next_idx
        .and_then(|i| items_before.get(i))
        .map(|i| i.text.clone())
        .unwrap_or_default();
    let control_summary = control
        .as_ref()
        .map(summary_for_control)
        .unwrap_or_default();
    let round_meta = || state::RoundMeta {
        item_index: next_idx,
        item_text: item_text.clone(),
        round_kind: round_kind.clone(),
        variant: if round_kind.is_empty() {
            String::new()
        } else if variant_status.trim().is_empty() {
            state::VARIANT_MODEL.to_string()
        } else {
            variant_status.clone()
        },
        variant_prompt: if round_kind.is_empty() {
            String::new()
        } else if variant_prompt.trim().is_empty() {
            llm::PROMPT_VERSION_TASK.to_string()
        } else {
            variant_prompt.clone()
        },
        control_summary: control_summary.clone(),
        policy_version: policy.version.clone(),
        hint_budget: policy.hint_budget,
        step_id: String::new(),
        unit_id: String::new(),
    };

    let judge_failed = |msg: String, err: String, verifier_id: &str| FeedbackView {
        feedback: "点评未生成，已保留你的作答".into(),
        passed: false,
        left,
        done,
        total,
        items: items_before.clone(),
        status: "judge_failed".into(),
        degraded: false,
        verifier: verifier_id.to_string(),
        verdict: String::new(),
        judge_failed: true,
        message: msg,
        error: err,
        attribution: String::new(),
        error_point: String::new(),
        misconception: String::new(),
        next_focus: String::new(),
        policy_version: policy.version.clone(),
        feedback_tier: policy.feedback_tier.clone(),
    };

    // 1) 本地确定性判定（棋盘 / 带答案键的选择题）
    if let Some(v) = local {
        let hint = llm::LocalVerdictHint {
            passed: v.passed,
            reason: v.reason.clone(),
            verifier: v.verifier.clone(),
        };
        if offline {
            let started = Instant::now();
            let feedback = coach::cap_feedback_for_policy(
                &policy,
                &format!("离线本地判定（{}）：{}", v.verifier, v.reason),
            );
            let verdict = format!(
                "{}（离线本地判定 {}）",
                if v.passed { "过" } else { "再练" },
                v.verifier
            );
            if let Some(idx) = next_idx {
                state::mark_item(active, idx, v.passed);
            }
            let attr = offline_attribution();
            state::append_round_with_meta(
                active,
                task,
                did,
                &feedback,
                &verdict,
                &v.verifier,
                &hints_state,
                Some(&attr),
                &round_meta(),
            )?;
            mark_coach_judged(
                active,
                coach::JudgedRound {
                    direction: active.to_string(),
                    goal: log.goal.clone(),
                    task: task.to_string(),
                    did: did.to_string(),
                    feedback: feedback.clone(),
                    verdict: verdict.clone(),
                    passed: v.passed,
                    verifier: v.verifier.clone(),
                    control: control.clone().unwrap_or(serde_json::Value::Null),
                    hint_count,
                },
            );
            state::trace_event(
                state::TraceEvent::new("judge", "degraded", 0, "未配置模型，使用离线本地判定")
                    .duration(started.elapsed().as_millis() as u64)
                    .model("")
                    .prompt(llm::PROMPT_VERSION_JUDGE)
                    .verifier(&v.verifier)
                    .note(&trace_policy_note),
            );
            let after = state::parse_log(active);
            let (left, done, total) = feedback_counts(&after.items);
            return Ok(finish_feedback(
                FeedbackView {
                    feedback,
                    passed: v.passed,
                    left,
                    done,
                    total,
                    items: after.items,
                    status: "offline".into(),
                    degraded: true,
                    verifier: v.verifier,
                    verdict,
                    judge_failed: false,
                    message: String::new(),
                    error: "未配置模型".into(),
                    attribution: String::new(),
                    error_point: String::new(),
                    misconception: String::new(),
                    next_focus: String::new(),
                    policy_version: policy.version.clone(),
                    feedback_tier: policy.feedback_tier.clone(),
                },
                &attr,
            ));
        }
        let p = provider.expect("online implies provider");
        match llm::judge_cancellable_with_style(
            &log.goal,
            task,
            did,
            &log.recent.join("\n"),
            &p,
            Some(&hint),
            feedback_style,
            token,
        )
        .await
        {
            Ok(jr) => {
                if jr.tokens > 0 {
                    state::add_usage(jr.tokens);
                }
                // 本地 verifier 永远优先于模型 passed。
                let passed = v.passed;
                let attr = attr_from_judge(&jr.judge);
                let feedback = if jr.judge.feedback.trim().is_empty() {
                    format!("本地判定（{}）：{}", v.verifier, v.reason)
                } else {
                    jr.judge.feedback
                };
                let feedback = coach::cap_feedback_for_policy(&policy, &feedback);
                let verdict = format!(
                    "{}（本地判定 {}）",
                    if passed { "过" } else { "再练" },
                    v.verifier
                );
                if let Some(idx) = next_idx {
                    state::mark_item(active, idx, passed);
                }
                state::append_round_with_meta(
                    active,
                    task,
                    did,
                    &feedback,
                    &verdict,
                    &v.verifier,
                    &hints_state,
                    Some(&attr),
                    &round_meta(),
                )?;
                mark_coach_judged(
                    active,
                    coach::JudgedRound {
                        direction: active.to_string(),
                        goal: log.goal.clone(),
                        task: task.to_string(),
                        did: did.to_string(),
                        feedback: feedback.clone(),
                        verdict: verdict.clone(),
                        passed,
                        verifier: v.verifier.clone(),
                        control: control.clone().unwrap_or(serde_json::Value::Null),
                        hint_count,
                    },
                );
                clear_round_cache();
                let after = state::parse_log(active);
                let (left, done, total) = feedback_counts(&after.items);
                Ok(finish_feedback(
                    FeedbackView {
                        feedback,
                        passed,
                        left,
                        done,
                        total,
                        items: after.items,
                        status: "ok".into(),
                        degraded: false,
                        verifier: v.verifier,
                        verdict,
                        judge_failed: false,
                        message: String::new(),
                        error: String::new(),
                        attribution: String::new(),
                        error_point: String::new(),
                        misconception: String::new(),
                        next_focus: String::new(),
                        policy_version: policy.version.clone(),
                        feedback_tier: policy.feedback_tier.clone(),
                    },
                    &attr,
                ))
            }
            Err(e) => {
                if e.is_cancelled() {
                    return Err("已取消".into());
                }
                mark_coach_submitted_attempt(active, task, did);
                Ok(judge_failed(e.summary(), e.summary(), &v.verifier))
            }
        }
    } else {
        // 2) 文本题 / 无答案键：LLM 判定
        if offline {
            let started = Instant::now();
            let raw_feedback = if self_note.trim().is_empty() {
                "离线模式：点评未生成，已保留你的作答（离线自评，未计入进度）".into()
            } else {
                format!("离线自评（未调用模型）：{}", self_note.trim())
            };
            let feedback = coach::cap_feedback_for_policy(&policy, &raw_feedback);
            let verdict = "离线自评（未计入进度）".to_string();
            let attr = offline_attribution();
            state::append_round_with_meta(
                active,
                task,
                did,
                &feedback,
                &verdict,
                "offline-self",
                &hints_state,
                Some(&attr),
                &round_meta(),
            )?;
            mark_coach_judged(
                active,
                coach::JudgedRound {
                    direction: active.to_string(),
                    goal: log.goal.clone(),
                    task: task.to_string(),
                    did: did.to_string(),
                    feedback: feedback.clone(),
                    verdict: verdict.clone(),
                    passed: false,
                    verifier: "offline-self".into(),
                    control: control.clone().unwrap_or(serde_json::Value::Null),
                    hint_count,
                },
            );
            state::trace_event(
                state::TraceEvent::new("judge", "degraded", 0, "未配置模型，离线自评不计入进度")
                    .duration(started.elapsed().as_millis() as u64)
                    .model("")
                    .prompt(llm::PROMPT_VERSION_JUDGE)
                    .verifier("offline-self")
                    .note(&trace_policy_note),
            );
            let after = state::parse_log(active);
            let (left, done, total) = feedback_counts(&after.items);
            return Ok(finish_feedback(
                FeedbackView {
                    feedback,
                    passed: false,
                    left,
                    done,
                    total,
                    items: after.items,
                    status: "offline".into(),
                    degraded: true,
                    verifier: "offline-self".into(),
                    verdict,
                    judge_failed: false,
                    message: "离线自评，未计入进度".into(),
                    error: "未配置模型".into(),
                    attribution: String::new(),
                    error_point: String::new(),
                    misconception: String::new(),
                    next_focus: String::new(),
                    policy_version: policy.version.clone(),
                    feedback_tier: policy.feedback_tier.clone(),
                },
                &attr,
            ));
        }
        let p = provider.expect("online implies provider");
        match llm::judge_cancellable_with_style(
            &log.goal,
            task,
            did,
            &log.recent.join("\n"),
            &p,
            None,
            feedback_style,
            token,
        )
        .await
        {
            Ok(jr) => {
                if jr.tokens > 0 {
                    state::add_usage(jr.tokens);
                }
                let passed = jr.judge.passed;
                let attr = attr_from_judge(&jr.judge);
                let feedback = coach::cap_feedback_for_policy(&policy, &jr.judge.feedback);
                let verdict = format!("{}（模型判定）", if passed { "过" } else { "再练" });
                if let Some(idx) = next_idx {
                    state::mark_item(active, idx, passed);
                }
                state::append_round_with_meta(
                    active,
                    task,
                    did,
                    &feedback,
                    &verdict,
                    "llm-v1",
                    &hints_state,
                    Some(&attr),
                    &round_meta(),
                )?;
                mark_coach_judged(
                    active,
                    coach::JudgedRound {
                        direction: active.to_string(),
                        goal: log.goal.clone(),
                        task: task.to_string(),
                        did: did.to_string(),
                        feedback: feedback.clone(),
                        verdict: verdict.clone(),
                        passed,
                        verifier: "llm-v1".into(),
                        control: control.clone().unwrap_or(serde_json::Value::Null),
                        hint_count,
                    },
                );
                clear_round_cache();
                let after = state::parse_log(active);
                let (left, done, total) = feedback_counts(&after.items);
                Ok(finish_feedback(
                    FeedbackView {
                        feedback,
                        passed,
                        left,
                        done,
                        total,
                        items: after.items,
                        status: "ok".into(),
                        degraded: false,
                        verifier: "llm-v1".into(),
                        verdict,
                        judge_failed: false,
                        message: String::new(),
                        error: String::new(),
                        attribution: String::new(),
                        error_point: String::new(),
                        misconception: String::new(),
                        next_focus: String::new(),
                        policy_version: policy.version.clone(),
                        feedback_tier: policy.feedback_tier.clone(),
                    },
                    &attr,
                ))
            }
            Err(e) => {
                if e.is_cancelled() {
                    return Err("已取消".into());
                }
                mark_coach_submitted_attempt(active, task, did);
                Ok(judge_failed(e.summary(), e.summary(), "llm-v1"))
            }
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_round(
    app: tauri::AppHandle,
    task: String,
    did: String,
    self_note: String,
    control: Option<serde_json::Value>,
    doc: Option<serde_json::Value>,
) -> Result<FeedbackView, String> {
    emit_phase(&app, "判定");
    let active = state::current_direction();
    let token = begin_request("submit_round");
    let control = merge_doc_into_control(control, doc);
    let res = submit_core(&active, &task, &did, &self_note, control, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    res
}

/// 作答前逐级提示：按当前地图项策略硬控预算（未学/在学 2 级，已通过 1 级），逐级请求；提交后硬拒绝。
#[tauri::command(rename_all = "snake_case")]
pub async fn request_hint(
    app: tauri::AppHandle,
    level: u32,
    task: String,
    control: Option<serde_json::Value>,
    doc: Option<serde_json::Value>,
) -> Result<HintView, String> {
    emit_phase(&app, "提示");
    let active = state::current_direction();
    if active.is_empty() {
        emit_phase(&app, "");
        return Err("还没有方向".into());
    }
    let log = state::parse_log(&active);
    let item = match state::select_next_round(&log) {
        Some(v) => v.text,
        None => match state::next_item(&active) {
            Some((_, t)) => t,
            None => {
                emit_phase(&app, "");
                return Err("当前没有可提示的题目".into());
            }
        },
    };
    let (delivered, submitted, stored_task, policy) = match coach_hint_snapshot(&active, &task) {
        Ok(v) => v,
        Err(e) => {
            emit_phase(&app, "");
            return Err(e);
        }
    };
    if let Err(e) = coach::validate_hint_request_for(&policy, level, &delivered, submitted) {
        emit_phase(&app, "");
        return Err(e);
    }
    let task_use = if task.trim().is_empty() {
        if stored_task.trim().is_empty() { item } else { stored_task }
    } else {
        task.trim().to_string()
    };
    let control = merge_doc_into_control(
        control.or_else(|| cached_control(&active, &task_use)),
        doc,
    )
    .unwrap_or_else(|| serde_json::json!({"type": "text"}));
    let s = state::settings();
    let p = effective_provider(&s);
    let token = begin_request("hint");
    let res = coach::generate_hint_with_policy(
        &log.goal,
        &task_use,
        level,
        &control,
        &p,
        &token,
        &policy,
    )
    .await;
    end_request(&token);
    emit_phase(&app, "");
    match res {
        Err(e) if e.is_cancelled() => Err("已取消".into()),
        Err(e) => Err(e.to_string()),
        Ok(out) => {
            if out.tokens > 0 {
                state::add_usage(out.tokens);
            }
            let entry = coach::HintEntry {
                level,
                text: out.text.clone(),
                source: out.source.clone(),
                offline: out.offline,
                leak_filtered: out.leak_filtered,
            };
            let budget = record_coach_hint(&active, &task_use, level, entry)?;
            Ok(HintView {
                level,
                text: out.text,
                source: out.source,
                offline: out.offline,
                leak_filtered: out.leak_filtered,
                degraded: out.degraded,
                error: out.error,
                used: budget.used,
                max: budget.max,
                remaining: budget.remaining,
                prompt_version: llm::PROMPT_VERSION_HINT.to_string(),
                policy_version: budget.policy_version,
            })
        }
    }
}

/// 判后复盘讲解：仅对已提交并判定的本轮开放；不改写原作答/原点评/判定，结果写入该轮 md 日志。
#[tauri::command(rename_all = "snake_case")]
pub async fn request_review(
    app: tauri::AppHandle,
    task: String,
) -> Result<ReviewView, String> {
    emit_phase(&app, "复盘");
    let active = state::current_direction();
    if active.is_empty() {
        emit_phase(&app, "");
        return Err("还没有方向".into());
    }
    let (mut judged, cached) = match coach_review_snapshot(&active, &task) {
        Ok(v) => v,
        Err(e) => {
            emit_phase(&app, "");
            return Err(e);
        }
    };
    if let Some(out) = cached {
        emit_phase(&app, "");
        return Ok(review_view(&out));
    }
    if judged.goal.trim().is_empty() {
        judged.goal = state::parse_log(&active).goal;
    }
    let s = state::settings();
    let p = effective_provider(&s);
    let token = begin_request("review");
    let res = coach::generate_review(&judged, &p, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    match res {
        Err(e) if e.is_cancelled() => Err("已取消".into()),
        Err(e) => Err(e.to_string()),
        Ok(out) => {
            if out.tokens > 0 {
                state::add_usage(out.tokens);
            }
            state::append_round_review(&active, &out.text)?;
            store_coach_review(&active, &judged.task, out.clone());
            Ok(review_view(&out))
        }
    }
}

/// D1 遗留修复：重新生成判后复盘。仍走同一套安全约束；成功则替换该轮 md 的复盘行并更新 UI；
/// 离线/模型失败时保留上一版复盘并返回明确错误（不破坏既有内容）；取消同样保留上一版。
#[tauri::command(rename_all = "snake_case")]
pub async fn regenerate_review(
    app: tauri::AppHandle,
    task: String,
) -> Result<ReviewView, String> {
    emit_phase(&app, "复盘");
    let active = state::current_direction();
    if active.is_empty() {
        emit_phase(&app, "");
        return Err("还没有方向".into());
    }
    let token = begin_request("review");
    let res = regenerate_review_core(&active, &task, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    res
}

pub(crate) async fn regenerate_review_core(
    active: &str,
    task: &str,
    token: &CancelToken,
) -> Result<ReviewView, String> {
    let (mut judged, cached_previous) = coach_review_snapshot(active, task)?;
    // 若 pending/内存里没有上一版（例如旧日志/迁移场景），从该轮 md 的复盘行兜底，
    // 确保离线/失败时也不会销毁已有复盘。
    let previous = cached_previous.or_else(|| {
        let log = state::parse_log(active);
        log.rounds
            .last()
            .map(|r| r.review.trim().to_string())
            .filter(|t| !t.is_empty())
            .map(|text| {
                let off = text.starts_with("离线复盘") || text.starts_with("复盘未生成");
                coach::ReviewOutcome {
                    text,
                    tokens: 0,
                    source: if off { "offline".into() } else { "model".into() },
                    offline: off,
                    degraded: off,
                    error: if off { "上一版复盘（降级/离线）".into() } else { String::new() },
                }
            })
    });
    if judged.goal.trim().is_empty() {
        judged.goal = state::parse_log(active).goal;
    }
    let s = state::settings();
    let p = effective_provider(&s);
    let res = coach::generate_review(&judged, &p, token).await;
    match res {
        Err(e) if e.is_cancelled() => Err("已取消".into()),
        Err(e) => Err(e.to_string()),
        Ok(out) => {
            if out.tokens > 0 {
                state::add_usage(out.tokens);
            }
            let failed = out.offline || out.degraded;
            if failed {
                if let Some(prev) = previous {
                    let mut v = review_view(&prev);
                    v.kept_previous = true;
                    v.regenerate_error = if out.error.trim().is_empty() {
                        "重新生成未成功（离线/降级），已保留上一版复盘".to_string()
                    } else {
                        format!("重新生成未成功，已保留上一版复盘：{}", out.error)
                    };
                    return Ok(v);
                }
            }
            state::append_round_review(active, &out.text)?;
            store_coach_review(active, &judged.task, out.clone());
            let mut v = review_view(&out);
            v.regenerated = true;
            Ok(v)
        }
    }
}

/// D3 方向级阶段复盘/学习报告：本地统计版始终可用；有模型时额外润色，失败/离线/不合规自动回退并标注。
/// 报告独立写入 logs/reviews/<方向>.md（覆盖为最新一份），不修改每轮 md 日志。
#[tauri::command(rename_all = "snake_case")]
pub async fn generate_report(
    app: tauri::AppHandle,
    direction: Option<String>,
) -> Result<crate::report::ReportView, String> {
    emit_phase(&app, "阶段复盘");
    let target = match notebook_target(direction) {
        Ok(t) => t,
        Err(e) => {
            emit_phase(&app, "");
            return Err(e);
        }
    };
    if !state::direction_exists(&target) {
        emit_phase(&app, "");
        return Err("找不到方向日志".into());
    }
    let s = state::settings();
    let p = effective_provider(&s);
    let token = begin_request("report");
    let res = crate::report::generate_report(&target, &p, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    match res {
        Err(e) => Err(e),
        Ok(out) => {
            if out.tokens > 0 {
                state::add_usage(out.tokens);
            }
            Ok(out.view)
        }
    }
}

/// 配置界面里的「测试」：允许先用表单里尚未保存的值试连，不落盘。
/// 同时验证主模型与质量模型是否可达。
#[tauri::command(rename_all = "snake_case")]
pub async fn test_connection(
    api_key: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    quality_model: Option<String>,
    provider_id: Option<String>,
) -> PingView {
    let s = state::settings();
    let has_provider_id = provider_id
        .as_deref()
        .map(|x| !x.trim().is_empty())
        .unwrap_or(false);
    let mut p = provider_id
        .as_deref()
        .filter(|x| !x.trim().is_empty())
        .and_then(|id| s.providers.iter().find(|p| p.id == id).cloned())
        .or_else(|| s.active_provider().cloned())
        .unwrap_or_else(|| state::ProviderConfig {
            id: String::new(),
            name: String::new(),
            base_url: state::DEFAULT_BASE_URL.into(),
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::DEFAULT_MODEL.into(),
            api_key: String::new(),
        });
    if let Some(v) = base_url {
        if !v.trim().is_empty() {
            p.base_url = v.trim().trim_end_matches('/').to_string();
        }
    }
    if let Some(v) = model {
        if !v.trim().is_empty() {
            p.model = v.trim().to_string();
        }
    }
    if let Some(v) = quality_model {
        if !v.trim().is_empty() {
            p.quality_model = v.trim().to_string();
        }
    }
    if let Some(ref v) = api_key {
        if !v.trim().is_empty() {
            p.api_key = v.trim().to_string();
        }
    }
    // 新建本地配置的表单测试：不要沿用当前远端 provider 的旧密钥。
    if !has_provider_id
        && p.is_local()
        && p.has_key()
        && api_key.as_deref().map(|x| x.trim().is_empty()).unwrap_or(true)
    {
        p.api_key.clear();
    }
    if p.base_url.trim().is_empty() {
        p.base_url = state::DEFAULT_BASE_URL.into();
    }
    if p.model.trim().is_empty() {
        p.model = state::DEFAULT_MODEL.into();
    }
    if p.quality_model.trim().is_empty() {
        p.quality_model = p.model.clone();
    }
    let token = begin_request("ping");
    let main_started = Instant::now();
    let main_model = p.model.clone();
    let quality_model = p.quality_model.clone();
    let (main_res, quality_res, quality_dur): (
        Result<(u64, String), llm::LlmError>,
        Result<(u64, String), llm::LlmError>,
        u64,
    ) = if quality_model.trim() == main_model.trim() {
        let r = llm::ping_model(&p, &main_model, &token).await;
        let dur = r.as_ref().map(|(ms, _)| *ms).unwrap_or(0);
        (r.clone(), r, dur)
    } else {
        let (a, b) = tokio::join!(
            llm::ping_model(&p, &main_model, &token),
            async {
                let t0 = Instant::now();
                let r = llm::ping_model(&p, &quality_model, &token).await;
                (r, t0.elapsed().as_millis() as u64)
            }
        );
        (a, b.0, b.1)
    };
    let _ = main_started;
    end_request(&token);

    let main_ok = main_res.is_ok();
    let quality_ok = quality_res.is_ok();
    let main_message = match &main_res {
        Ok((ms, reply)) => format!("已连通 · {}ms{}", ms, if reply.is_empty() { String::new() } else { format!(" · {}", reply) }),
        Err(e) => e.summary(),
    };
    let quality_message = match &quality_res {
        Ok((ms, reply)) => format!("已连通 · {}ms{}", ms, if reply.is_empty() { String::new() } else { format!(" · {}", reply) }),
        Err(e) => e.summary(),
    };
    let trace_ping = |stage: &str, model: &str, res: &Result<(u64, String), llm::LlmError>, dur: u64| {
        let (result, error) = match res {
            Ok(_) => ("ok", String::new()),
            Err(e) if e.is_cancelled() => ("cancelled", e.trace_detail()),
            Err(e) => ("error", e.trace_detail()),
        };
        state::trace_event(
            state::TraceEvent::new(stage, result, 0, &error)
                .duration(dur)
                .model(model)
                .prompt("ping"),
        );
    };
    let main_ms = main_res.as_ref().map(|(ms, _)| *ms).unwrap_or(0);
    trace_ping("ping.main", &main_model, &main_res, main_ms);
    trace_ping("ping.quality", &quality_model, &quality_res, quality_dur);

    let (ok, message, ms) = if main_ok && quality_ok {
        let qms = quality_res.as_ref().map(|(ms, _)| *ms).unwrap_or(0);
        let msg = if quality_model.trim() == main_model.trim() {
            main_message.clone()
        } else {
            format!(
                "已连通 · 主模型 {} · 质量模型 {}",
                main_res.as_ref().map(|(ms, _)| format!("{}ms", ms)).unwrap_or_default(),
                format!("{}ms", qms)
            )
        };
        (true, msg, main_ms)
    } else if main_ok {
        (
            false,
            format!("主模型已连通（{}ms）· 质量模型失败：{}", main_ms, quality_message),
            main_ms,
        )
    } else {
        let msg = if quality_ok {
            format!("主模型失败：{}；质量模型已连通", main_message)
        } else if quality_model.trim() == main_model.trim() {
            format!("连接失败：{}", main_message)
        } else {
            format!("主模型失败：{}；质量模型失败：{}", main_message, quality_message)
        };
        (false, msg, main_ms)
    };
    PingView {
        ok,
        message,
        ms,
        main_ok,
        quality_ok,
        main_message,
        quality_message,
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn switch_direction(name: String) -> StateView {
    cancel_inflight();
    state::set_current(&name);
    clear_round_cache();
    reset_coach_memory();
    state_view()
}

/// 「新方向」是一个明确的视图意图（进门），不是"清掉 active 再碰运气让 get_round 报错"。
#[tauri::command(rename_all = "snake_case")]
pub fn new_direction(app: tauri::AppHandle) -> StateView {
    cancel_inflight();
    let prev = state::current_direction();
    if !prev.is_empty() {
        state::clear_pending(&prev);
    }
    state::set_current("");
    clear_round_cache();
    reset_coach();
    emit_view(&app, "entry");
    if let Some(w) = window(&app, "board") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    state_view()
}

#[tauri::command(rename_all = "snake_case")]
pub fn system() -> SystemView {
    system_view()
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_settings(
    api_key: String,
    base_url: String,
    model: String,
    quality_model: String,
) -> SystemView {
    let _ = state::legacy_set_settings(&api_key, &base_url, &model, &quality_model);
    system_view()
}

// ---------------------------------------------------------------- Provider 多配置

#[tauri::command(rename_all = "snake_case")]
pub fn save_provider(
    id: Option<String>,
    name: String,
    base_url: String,
    model: String,
    quality_model: String,
    api_key: Option<String>,
    clear_key: Option<bool>,
    make_active: Option<bool>,
) -> Result<SystemView, String> {
    state::upsert_provider(
        id.as_deref(),
        &name,
        &base_url,
        &model,
        &quality_model,
        api_key.as_deref(),
        clear_key.unwrap_or(false),
        make_active.unwrap_or(true),
    )?;
    Ok(system_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn delete_provider(id: String) -> Result<SystemView, String> {
    state::delete_provider(&id)?;
    Ok(system_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_active_provider(id: String) -> Result<SystemView, String> {
    state::set_active_provider(&id)?;
    Ok(system_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn clear_provider_key(id: String) -> Result<SystemView, String> {
    state::clear_provider_key(&id)?;
    Ok(system_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn dismiss_onboarding() -> Result<StateView, String> {
    state::dismiss_onboarding()?;
    Ok(state_view())
}

// ---------------------------------------------------------------- 方向管理 / 导出导入

#[tauri::command(rename_all = "snake_case")]
pub fn rename_direction(old_name: String, new_name: String) -> Result<StateView, String> {
    state::rename_direction(&old_name, &new_name)?;
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn delete_direction(name: String) -> Result<StateView, String> {
    state::delete_direction(&name)?;
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_item_state(name: String, index: usize, state: String) -> Result<StateView, String> {
    state::set_item_state(&name, index, &state)?;
    let active = state::current_direction();
    if name == active {
        state::clear_pending(&active);
        clear_round_cache();
        reset_coach();
    }
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn rename_misconception(
    direction: Option<String>,
    old_tag: String,
    new_tag: String,
) -> Result<StateView, String> {
    let target = notebook_target(direction)?;
    state::rename_misconception(&target, &old_tag, &new_tag)?;
    clear_round_cache();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn remove_misconception(
    direction: Option<String>,
    tag: String,
) -> Result<StateView, String> {
    let target = notebook_target(direction)?;
    state::remove_misconception(&target, &tag)?;
    clear_round_cache();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn restore_misconception(
    direction: Option<String>,
    tag: String,
) -> Result<StateView, String> {
    let target = notebook_target(direction)?;
    state::restore_misconception(&target, &tag)?;
    clear_round_cache();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn redraw_map(app: tauri::AppHandle, name: Option<String>) -> Result<StateView, String> {
    emit_phase(&app, "重画地图");
    let token = begin_request("redraw_map");
    let target = name
        .filter(|x| !x.trim().is_empty())
        .unwrap_or_else(state::current_direction);
    let res = redraw_map_impl(&target, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    res
}

async fn redraw_map_impl(name: &str, token: &CancelToken) -> Result<StateView, String> {
    let safe = state::sanitize_direction_name(name);
    if safe.is_empty() {
        return Err("还没有方向".into());
    }
    let log = state::parse_log(&safe);
    let prompt_source = if !log.goal.trim().is_empty() {
        log.goal.clone()
    } else {
        safe.clone()
    };
    let s = state::settings();
    let p = effective_provider(&s);
    let r = llm::clarify_cancellable(&prompt_source, &p, token)
        .await
        .map_err(|e| e.to_string())?;
    if r.tokens > 0 {
        state::add_usage(r.tokens);
    }
    state::replace_map(&safe, &r.clarify.map)?;
    state::clear_pending(&safe);
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

fn resolve_export_path(path: Option<String>) -> std::path::PathBuf {
    let raw = path.unwrap_or_default().trim().to_string();
    if raw.is_empty() {
        return state::default_export_path();
    }
    let p = std::path::PathBuf::from(&raw);
    if raw.ends_with('/') || raw.ends_with('\\') || p.is_dir() {
        return p.join(state::default_export_filename());
    }
    if p.extension().is_none() {
        return p.with_extension("zip");
    }
    p
}

fn resolve_import_path(path: Option<String>) -> std::path::PathBuf {
    let raw = path.unwrap_or_default().trim().to_string();
    if raw.is_empty() {
        state::latest_export_path()
    } else {
        std::path::PathBuf::from(raw)
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn default_export_path() -> String {
    state::default_export_path().to_string_lossy().to_string()
}

#[tauri::command(rename_all = "snake_case")]
pub fn default_import_path() -> String {
    state::latest_export_path().to_string_lossy().to_string()
}

#[tauri::command(rename_all = "snake_case")]
pub fn export_data(path: Option<String>) -> Result<ExportView, String> {
    let entries = state::export_entries()?;
    let count = entries
        .iter()
        .filter(|(n, _)| {
            n.starts_with("logs/")
                && !n.starts_with("logs/reviews/")
                && !n.starts_with("logs/pending/")
        })
        .count();
    let bytes = crate::zipmini::write_zip(&entries)?;
    let target = resolve_export_path(path);
    state::atomic_write(&target, &bytes).map_err(|e| format!("写导出包失败：{}", e))?;
    let path_text = target.to_string_lossy().to_string();
    Ok(ExportView {
        ok: true,
        path: path_text.clone(),
        message: format!("已导出 {} 个方向（不含密钥）：{}", count, path_text),
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn import_preview(path: Option<String>) -> Result<ImportPreviewView, String> {
    let source = resolve_import_path(path);
    let bytes = std::fs::read(&source).map_err(|e| format!("读不到导出包：{}", e))?;
    let entries = crate::zipmini::read_zip(&bytes)?;
    let p = state::preview_import_entries(&entries)?;
    Ok(ImportPreviewView {
        path: source.to_string_lossy().to_string(),
        exported_at: p.exported_at,
        direction_count: p.directions.len(),
        round_count: p.round_count,
        report_count: p.report_count,
        pending_count: p.pending_count,
        directions: p.directions,
        will_replace_existing: !p.replace_directions.is_empty(),
        replace_directions: p.replace_directions,
        new_directions: p.new_directions,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn import_data(
    path: Option<String>,
    confirm: Option<bool>,
) -> Result<ImportResultView, String> {
    if confirm != Some(true) {
        return Err("导入需要先预览并确认；未确认时不会改动本地数据".into());
    }
    let source = resolve_import_path(path);
    let bytes = std::fs::read(&source).map_err(|e| format!("读不到导出包：{}", e))?;
    let entries = crate::zipmini::read_zip(&bytes)?;
    let outcome = state::import_entries_with_outcome(&entries)?;
    clear_round_cache();
    reset_coach();
    let mut message = format!(
        "已导入 {} 个方向 / {} 轮记录",
        outcome.direction_count, outcome.round_count
    );
    if !outcome.replaced_directions.is_empty() {
        message.push_str(&format!(
            "；替换现有方向 {} 个（{}）",
            outcome.replaced_directions.len(),
            outcome.replaced_directions.join("、")
        ));
    }
    if !outcome.added_directions.is_empty() {
        message.push_str(&format!(
            "；新增方向 {} 个（{}）",
            outcome.added_directions.len(),
            outcome.added_directions.join("、")
        ));
    }
    message.push_str(&format!("；导入前已备份原日志到：{}", outcome.backup_path));
    Ok(ImportResultView {
        state: state_view(),
        backup_path: outcome.backup_path.clone(),
        message,
        direction_count: outcome.direction_count,
        round_count: outcome.round_count,
        report_count: outcome.report_count,
        replaced_directions: outcome.replaced_directions,
        added_directions: outcome.added_directions,
    })
}

// ---------------------------------------------------------------- Phase I: Agent mode commands

fn agent_provider() -> Result<state::ProviderConfig, String> {
    let s = state::settings();
    let p = effective_provider(&s);
    // Agent mode is the one online flow. A provider is usable when it has a key OR is a
    // local OpenAI-compatible endpoint (Ollama etc.), matching state::Settings::online().
    if !p.configured() {
        return Err("未配置模型：请先在模型设置中填写 API Key 或本地端点".into());
    }
    Ok(p)
}

fn agent_active_direction() -> Result<String, String> {
    let d = state::current_direction();
    if d.trim().is_empty() {
        Err("还没有方向".into())
    } else {
        Ok(d)
    }
}

fn agent_goal_for(direction: &str) -> String {
    let log = state::parse_log(direction);
    if log.goal.trim().is_empty() {
        direction.to_string()
    } else {
        log.goal
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_state() -> agent_flow::AgentStateView {
    let d = state::current_direction();
    if d.trim().is_empty() {
        return agent_flow::AgentStateView::none("", "");
    }
    agent_flow::current_state_view(&d)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_start(app: tauri::AppHandle) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let goal = agent_goal_for(&direction);
    let history = agent_flow::load_session(&direction)
        .and_then(|s| s.plan_version)
        .map(|v| agent_flow::load_plan_meta(&direction, v).feedback)
        .unwrap_or_default();
    let token = begin_request("agent_start");
    let mut budget = agent_flow::AgentBudget::standard();
    emit_phase(&app, "正在联网检索可靠来源…");
    let web = crate::research::fetch_web_research(&goal, &direction, &token).await;
    if token.is_cancelled() {
        end_request(&token);
        emit_phase(&app, "");
        return Err("已取消".into());
    }
    if web.network_used {
        emit_phase(
            &app,
            &format!("已抓取 {} 个可靠来源，正在整理调研笔记并生成计划…", web.sources.len()),
        );
    } else {
        emit_phase(&app, "未联网检索，正在基于模型知识生成学习计划…");
    }
    let client = agent_flow::RealRoleClient { provider };
    let res = agent_flow::run_plan_stage(
        &client,
        &mut budget,
        &direction,
        &goal,
        &history,
        &token,
        true,
        Some(&web),
    )
    .await;
    end_request(&token);
    match res {
        Ok(out) => {
            if web.network_used {
                emit_phase(&app, "调研完成，正在整理可协商的学习计划…");
            } else {
                emit_phase(&app, "已基于模型知识生成计划（未联网检索）…");
            }
            let mut sess = agent_flow::AgentSession {
                schema_version: agent_flow::AGENT_SESSION_SCHEMA.into(),
                direction: direction.clone(),
                goal: goal.clone(),
                phase: "negotiating".into(),
                plan_version: Some(out.meta.version),
                confirmed_version: None,
                plan_versions: vec![out.meta.version],
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: chrono::Utc::now().to_rfc3339(),
                ..Default::default()
            };
            agent_flow::save_plan_version(&direction, &out.plan, &out.meta)?;
            agent_flow::apply_budget(&mut sess, &budget);
            agent_flow::save_session(&sess)?;
            emit_phase(&app, "");
            Ok(agent_flow::build_plan_view(&direction, &sess, None))
        }
        Err(e) => {
            // Persist planning phase so the UI can recover/retry without stale partial plan.
            let sess = agent_flow::AgentSession {
                schema_version: agent_flow::AGENT_SESSION_SCHEMA.into(),
                direction: direction.clone(),
                goal,
                phase: "planning".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
                ..Default::default()
            };
            let _ = agent_flow::save_session(&sess);
            emit_phase(&app, "");
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_plan_feedback(
    app: tauri::AppHandle,
    feedback: String,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let mut sess = agent_flow::load_session(&direction).ok_or_else(|| "还没有学习计划".to_string())?;
    let cur_ver = sess.plan_version.ok_or_else(|| "还没有学习计划".to_string())?;
    let old_plan = agent_flow::load_plan_version(&direction, cur_ver)
        .ok_or_else(|| "找不到当前计划".to_string())?;
    let fb = feedback.trim().to_string();
    if fb.is_empty() {
        return Err("请先写下你对计划的反馈".into());
    }
    let token = begin_request("agent_plan_feedback");
    let mut budget = agent_flow::AgentBudget::standard();
    emit_phase(&app, "正在按你的反馈调整计划…");
    let client = agent_flow::RealRoleClient { provider };
    let res = agent_flow::run_negotiate_stage(&client, &mut budget, &old_plan, &fb, &token).await;
    end_request(&token);
    match res {
        Ok(out) => {
            let new_ver = sess.plan_versions.iter().max().copied().unwrap_or(cur_ver) + 1;
            let mut new_plan = out.plan;
            new_plan.version = new_ver;
            let prev_meta = agent_flow::load_plan_meta(&direction, cur_ver);
            let meta = agent_flow::PlanVersionMeta {
                schema_version: agent_flow::AGENT_PLAN_SCHEMA.into(),
                version: new_ver,
                created_at: chrono::Utc::now().to_rfc3339(),
                feedback: fb.clone(),
                negotiation_md: out.negotiation_md.clone(),
                reply: out.reply.clone(),
                research_md: prev_meta.research_md.clone(),
                diff: Some(out.diff.clone()),
                degraded: prev_meta.degraded,
            };
            agent_flow::save_plan_version(&direction, &new_plan, &meta)?;
            sess.plan_version = Some(new_ver);
            sess.plan_versions.push(new_ver);
            sess.phase = "negotiating".into();
            agent_flow::apply_budget(&mut sess, &budget);
            agent_flow::save_session(&sess)?;
            emit_phase(&app, "");
            Ok(agent_flow::build_plan_view(&direction, &sess, None))
        }
        Err(e) => {
            emit_phase(&app, "");
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_plan_view(version: Option<u32>) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let sess = agent_flow::load_session(&direction).ok_or_else(|| "还没有学习计划".to_string())?;
    let v = version.or(sess.plan_version).unwrap_or(1);
    if agent_flow::load_plan_version(&direction, v).is_none() {
        return Err(format!("找不到计划版本 v{}", v));
    }
    Ok(agent_flow::build_plan_view(&direction, &sess, Some(v)))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_plan_confirm(
    version: Option<u32>,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let mut sess = agent_flow::load_session(&direction).ok_or_else(|| "还没有学习计划".to_string())?;
    let ver = version.or(sess.plan_version).unwrap_or(1);
    let mut plan = agent_flow::load_plan_version(&direction, ver)
        .ok_or_else(|| format!("找不到计划版本 v{}", ver))?;
    let mut meta = agent_flow::load_plan_meta(&direction, ver);
    // Record confirmation in negotiation history + plan meta.
    let ts = chrono::Utc::now().to_rfc3339();
    plan.version = ver;
    plan.negotiation_history.push(agent_flow::NegotiationEntry {
        round: ver,
        feedback: meta.feedback.clone(),
        confirmed: true,
        kept: Vec::new(),
        changed: Vec::new(),
        confirmation_note: "用户确认计划".into(),
        created_at: ts.clone(),
    });
    meta.negotiation_md = format!("{}（已确认 v{}）", meta.negotiation_md, ver);
    meta.reply = meta.negotiation_md.clone();
    agent_flow::save_plan_version(&direction, &plan, &meta)?;
    sess.plan_version = Some(ver);
    sess.confirmed_version = Some(ver);
    sess.phase = "learning".into();
    sess.confirmed_at = ts;
    sess.current_unit_id.clear();
    sess.current_step_id.clear();
    sess.step_seq = 0;
    sess.current_unit_index = None;
    sess.local_revision_count = 0;
    agent_flow::clear_pending(&direction);
    agent_flow::clear_candidate(&direction);
    // Map plan units onto existing map/progress md (old map/log readable + existing UI/log works).
    let map: Vec<String> = plan
        .units_flat()
        .into_iter()
        .map(|(_, u)| {
            let what = u.what.trim();
            if what.is_empty() {
                u.title.clone()
            } else {
                format!("{}：{}", u.title, what)
            }
        })
        .collect();
    if !map.is_empty() {
        state::replace_map(&direction, &map)?;
    }
    state::clear_pending(&direction);
    clear_round_cache();
    agent_flow::save_session(&sess)?;
    Ok(agent_flow::build_plan_view(&direction, &sess, Some(ver)))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_generate_step(
    app: tauri::AppHandle,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let mut sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习计划，请先生成并确认计划".to_string())?;
    let ver = sess.confirmed_version.ok_or_else(|| "计划还未确认".to_string())?;
    let plan = agent_flow::load_plan_version(&direction, ver)
        .ok_or_else(|| "找不到已确认计划".to_string())?;
    let log = state::parse_log(&direction);
    let step_number = sess.step_seq + 1;
    let token = begin_request("agent_generate_step");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    emit_phase(&app, &format!("正在生成第 {} 步教案…", step_number));
    let decision = agent_flow::run_next_step_decision(
        &client,
        &mut budget,
        &plan,
        &sess,
        &log.items,
        &token,
    )
    .await;
    let decision = match decision {
        Ok(Some(d)) => d,
        Ok(None) => {
            end_request(&token);
            agent_flow::apply_budget(&mut sess, &budget);
            let _ = agent_flow::save_session(&sess);
            emit_phase(&app, "");
            let done = log.items.iter().filter(|i| i.state == "x").count();
            let total = log.items.len();
            return Ok(agent_flow::AgentStateView {
                exists: true,
                kind: "done".into(),
                direction: direction.clone(),
                goal: sess.goal.clone(),
                phase: "done".into(),
                payload: serde_json::json!({
                    "progress": {"done": done, "total": total, "items": log.items},
                    "plan_version": ver,
                    "attempts": sess.learner.attempts,
                    "summary": "计划内单元已全部完成，可查看记录/报告或继续向 Conductor 反馈调整计划。",
                }),
            });
        }
        Err(e) => {
            end_request(&token);
            emit_phase(&app, "");
            if e == "已取消" {
                return Err(e);
            }
            // Orchestrator decision failure -> deterministic choice is handled inside; only budget/cancel surfaces here.
            return Err(e);
        }
    };
    let unit = plan
        .unit_by_id(&decision.unit_id)
        .cloned()
        .unwrap_or_else(|| plan.units_flat()[0].1.clone());
    let step_id = agent_flow::make_step_id(ver, &unit.id, step_number);
    emit_phase(&app, &format!("正在生成第 {} 步教案…", step_number));
    let gen = agent_flow::run_generate_candidate(
        &client,
        &mut budget,
        &direction,
        &plan,
        &unit,
        &decision,
        &sess.learner,
        &step_id,
        step_number,
        &token,
    )
    .await;
    end_request(&token);
    match gen {
        Ok(out) => {
            agent_flow::apply_budget(&mut sess, &budget);
            sess.step_seq = step_number;
            sess.plan_version = Some(ver);
            sess.confirmed_version = Some(ver);
            sess.phase = "learning".into();
            sess.current_unit_index = plan.unit_index(&unit.id);
            sess.current_unit_id = unit.id.clone();
            sess.current_step_id = step_id.clone();
            sess.learner.last_step_id = step_id.clone();
            agent_flow::save_candidate(&out.candidate)?;
            agent_flow::save_session(&sess)?;
            emit_phase(&app, "");
            Ok(agent_flow::AgentStateView {
                exists: true,
                kind: "needs_audit".into(),
                direction: direction.clone(),
                goal: sess.goal.clone(),
                phase: "reviewing".into(),
                payload: {
                    let mut p = serde_json::json!({
                        "candidate": {
                            "direction": out.candidate.direction,
                            "plan_version": out.candidate.plan_version,
                            "unit_id": out.candidate.unit_id,
                            "step_id": out.candidate.step_id,
                            "title": out.candidate.title,
                            "goal": out.candidate.goal,
                            "task": out.candidate.task,
                            "manifest": out.candidate.manifest,
                            "page_html": out.candidate.page_html,
                            "notes": out.candidate.notes,
                            "validation": out.candidate.validation,
                            "degraded": out.candidate.degraded,
                            "fallback_reason": out.candidate.fallback_reason,
                            "review_round": out.candidate.review_round,
                            "total_revisions": out.candidate.total_revisions,
                            "layout_repairs": out.candidate.layout_repairs,
                            "local_revision": out.candidate.local_revision,
                            "adaptation": out.candidate.adaptation,
                            "generator_attempts": out.candidate.generator_attempts,
                        },
                        "review_round": out.candidate.review_round,
                        "step_seq": sess.step_seq,
                        "fallback": out.fallback,
                        "review": {
                            "round": out.candidate.review_round,
                            "total_revisions": out.candidate.total_revisions,
                            "summary": sess.last_review_summary,
                        }
                    });
                    p["uses_step_id"] = serde_json::json!(step_id);
                    p
                },
            })
        }
        Err(e) => {
            emit_phase(&app, "");
            Err(e)
        }
    }
}

fn agent_view_after_review_outcome(
    direction: &str,
    out: agent_flow::ReviewStepOutcome,
    sess_fallback: agent_flow::AgentSession,
) -> agent_flow::AgentStateView {
    let sess = agent_flow::load_session(direction).unwrap_or(sess_fallback);
    if out.status == "needs_audit" {
        let mut payload = serde_json::json!({
            "candidate": {
                "direction": out.candidate.direction,
                "plan_version": out.candidate.plan_version,
                "unit_id": out.candidate.unit_id,
                "step_id": out.candidate.step_id,
                "title": out.candidate.title,
                "goal": out.candidate.goal,
                "task": out.candidate.task,
                "manifest": out.candidate.manifest,
                "page_html": out.candidate.page_html,
                "notes": out.candidate.notes,
                "validation": out.candidate.validation,
                "degraded": out.candidate.degraded,
                "fallback_reason": out.candidate.fallback_reason,
                "review_round": out.candidate.review_round,
                "total_revisions": out.candidate.total_revisions,
                "layout_repairs": out.candidate.layout_repairs,
                "local_revision": out.candidate.local_revision,
                "adaptation": out.candidate.adaptation,
                "generator_attempts": out.candidate.generator_attempts,
            },
            "review_round": out.review_round,
            "step_seq": sess.step_seq,
            "review": {
                "round": out.review_round,
                "total_revisions": out.candidate.total_revisions,
                "summary": out.summary,
                "issues_count": out.issues_count,
                "reviewer_called": out.reviewer_called,
                "degraded": out.degraded,
            }
        });
        payload["needs_reaudit"] = serde_json::json!(true);
        return agent_flow::AgentStateView {
            exists: true,
            kind: "needs_audit".into(),
            direction: direction.to_string(),
            goal: sess.goal.clone(),
            phase: "reviewing".into(),
            payload,
        };
    }
    let pending = out
        .pending
        .clone()
        .or_else(|| agent_flow::load_pending(direction));
    match pending {
        Some(p) => agent_flow::AgentStateView {
            exists: true,
            kind: "step".into(),
            direction: direction.to_string(),
            goal: sess.goal.clone(),
            phase: "learning".into(),
            payload: agent_flow::step_payload(direction, &p, &sess, true),
        },
        None => agent_flow::AgentStateView::none(direction, &sess.goal),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_review_step(
    app: tauri::AppHandle,
    audit: serde_json::Value,
    probe: serde_json::Value,
    ready: bool,
    load_error: Option<String>,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let ver = sess.confirmed_version.or(sess.plan_version).unwrap_or(1);
    let plan = agent_flow::load_plan_version(&direction, ver)
        .ok_or_else(|| "找不到当前计划".to_string())?;
    let mut candidate = agent_flow::load_candidate(&direction)
        .ok_or_else(|| "当前没有待审校页面".to_string())?;
    let unit_id = if candidate.unit_id.is_empty() {
        sess.current_unit_id.clone()
    } else {
        candidate.unit_id.clone()
    };
    let unit = plan
        .unit_by_id(&unit_id)
        .cloned()
        .or_else(|| plan.units_flat().first().map(|(_, u)| (*u).clone()))
        .ok_or_else(|| "计划没有单元".to_string())?;
    let token = begin_request("agent_review_step");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    let err = load_error.unwrap_or_default();
    let ready_ok = ready && err.trim().is_empty();
    if ready_ok {
        emit_phase(&app, "专家正在审校…");
    } else {
        emit_phase(&app, "页面加载异常，正在自动修订…");
    }
    let res = agent_flow::run_review_round(
        &client,
        &mut budget,
        &direction,
        &plan,
        &unit,
        sess.clone(),
        candidate.clone(),
        &audit,
        &probe,
        ready_ok,
        &err,
        &token,
    )
    .await;
    end_request(&token);
    match res {
        Ok(out) => {
            // Avoid stale local candidate shadowing a finalized pending step.
            if out.status == "ready" {
                agent_flow::clear_candidate(&direction);
            }
            let view = agent_view_after_review_outcome(&direction, out, sess);
            emit_phase(&app, "");
            Ok(view)
        }
        Err(e) => {
            emit_phase(&app, "");
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_repair_step(
    app: tauri::AppHandle,
    issues: Vec<String>,
    warnings: Vec<String>,
    audit: Option<serde_json::Value>,
    probe: Option<serde_json::Value>,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let ver = sess.confirmed_version.or(sess.plan_version).unwrap_or(1);
    let plan = agent_flow::load_plan_version(&direction, ver)
        .ok_or_else(|| "找不到当前计划".to_string())?;
    let candidate = match agent_flow::load_candidate(&direction) {
        Some(c) => c,
        None => {
            // Post-display render probe hard issue on the already-finalized pending page:
            // reconstruct a staging candidate from pending so Generator can repair it.
            let pending = agent_flow::load_pending(&direction)
                .ok_or_else(|| "当前没有待修复页面".to_string())?;
            let validation = agent_flow::validate_page(&pending.manifest, &pending.page_html);
            let mut c = agent_flow::AgentCandidate {
                schema_version: agent_flow::AGENT_CANDIDATE_SCHEMA.into(),
                direction: direction.clone(),
                plan_version: pending.plan_version,
                unit_id: pending.unit_id.clone(),
                step_id: pending.step_id.clone(),
                title: pending.title.clone(),
                goal: pending.goal.clone(),
                task: pending.task.clone(),
                manifest: pending.manifest.clone(),
                page_html: pending.page_html.clone(),
                notes: pending.notes.clone(),
                validation,
                generator_attempts: 1,
                validation_repairs: 0,
                review_round: 0,
                total_revisions: 0,
                layout_repairs: pending.layout_repair_count,
                local_revision: false,
                degraded: pending.degraded,
                fallback_reason: pending.fallback_reason.clone(),
                adaptation: pending.manifest.get("adaptation").cloned(),
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            if c.degraded {
                return Err("当前已是安全降级页面，无需再修复".into());
            }
            agent_flow::save_candidate(&c)?;
            c
        }
    };
    let unit_id = if candidate.unit_id.is_empty() {
        sess.current_unit_id.clone()
    } else {
        candidate.unit_id.clone()
    };
    let unit = plan
        .unit_by_id(&unit_id)
        .cloned()
        .or_else(|| plan.units_flat().first().map(|(_, u)| (*u).clone()))
        .ok_or_else(|| "计划没有单元".to_string())?;
    let token = begin_request("agent_repair_step");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    let audit_v = audit.unwrap_or_else(|| serde_json::json!({}));
    let probe_v = probe.unwrap_or_else(|| serde_json::json!({}));
    emit_phase(&app, "版式检查未通过，正在自动修订…");
    let res = agent_flow::run_layout_repair_round(
        &client,
        &mut budget,
        &direction,
        &plan,
        &unit,
        sess.clone(),
        candidate.clone(),
        issues,
        warnings,
        &audit_v,
        &probe_v,
        &token,
    )
    .await;
    end_request(&token);
    match res {
        Ok(out) => {
            if out.status == "ready" {
                agent_flow::clear_candidate(&direction);
            }
            let view = agent_view_after_review_outcome(&direction, out, sess);
            emit_phase(&app, "");
            Ok(view)
        }
        Err(e) => {
            emit_phase(&app, "");
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_revise_page(
    app: tauri::AppHandle,
    feedback: String,
) -> Result<agent_flow::AgentStateView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let mut sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let mut pending = agent_flow::load_pending(&direction)
        .ok_or_else(|| "当前没有学习步骤".to_string())?;
    if pending.local_revision_count >= agent_flow::MAX_LOCAL_REVISIONS {
        return Err("本步骤的页内反馈修订次数已用完（上限 2 次），可继续作答或进入下一步。".into());
    }
    let ver = pending.plan_version;
    let plan = agent_flow::load_plan_version(&direction, ver)
        .or_else(|| agent_flow::load_plan_version(&direction, sess.confirmed_version.unwrap_or(ver)))
        .ok_or_else(|| "找不到当前计划".to_string())?;
    let unit = plan
        .unit_by_id(&pending.unit_id)
        .cloned()
        .or_else(|| plan.units_flat().first().map(|(_, u)| (*u).clone()))
        .ok_or_else(|| "计划没有单元".to_string())?;
    let fb = feedback.trim().to_string();
    if fb.is_empty() {
        return Err("请先写下你的反馈".into());
    }
    let used = pending.local_revision_count;
    let token = begin_request("agent_revise_page");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    emit_phase(&app, "正在理解你的反馈…");
    let res = agent_flow::run_local_revision(
        &client,
        &mut budget,
        &direction,
        &plan,
        &unit,
        &pending,
        &fb,
        &token,
        used,
    )
    .await;
    end_request(&token);
    match res {
        Ok(out) => {
            // Consume one local revision slot immediately (bounded), record feedback event.
            pending.local_revision_count += 1;
            pending.updated_at = chrono::Utc::now().to_rfc3339();
            agent_flow::save_pending(&pending)?;
            sess.local_revision_count = pending.local_revision_count;
            sess.learner.feedback_events.push(agent_flow::PageFeedbackEvent {
                ts: chrono::Utc::now().to_rfc3339(),
                text: fb.clone(),
                intent: out.intent.clone(),
                guidance: out.guidance.clone(),
                revised: true,
            });
            sess.learner.revision_history.push(agent_flow::RevisionRecord {
                ts: chrono::Utc::now().to_rfc3339(),
                kind: "local_revision".into(),
                from_step: pending.step_id.clone(),
                feedback: fb.clone(),
                summary: out.guidance.clone(),
            });
            agent_flow::apply_budget(&mut sess, &budget);
            agent_flow::save_session(&sess)?;
            emit_phase(&app, "");
            Ok(agent_flow::AgentStateView {
                exists: true,
                kind: "needs_audit".into(),
                direction: direction.clone(),
                goal: sess.goal.clone(),
                phase: "reviewing".into(),
                payload: serde_json::json!({
                    "candidate": {
                        "direction": out.candidate.direction,
                        "plan_version": out.candidate.plan_version,
                        "unit_id": out.candidate.unit_id,
                        "step_id": out.candidate.step_id,
                        "title": out.candidate.title,
                        "goal": out.candidate.goal,
                        "task": out.candidate.task,
                        "manifest": out.candidate.manifest,
                        "page_html": out.candidate.page_html,
                        "notes": out.candidate.notes,
                        "validation": out.candidate.validation,
                        "degraded": out.candidate.degraded,
                        "fallback_reason": out.candidate.fallback_reason,
                        "review_round": out.candidate.review_round,
                        "total_revisions": out.candidate.total_revisions,
                        "layout_repairs": out.candidate.layout_repairs,
                        "local_revision": out.candidate.local_revision,
                        "adaptation": out.candidate.adaptation,
                        "generator_attempts": out.candidate.generator_attempts,
                    },
                    "review_round": 0,
                    "step_seq": sess.step_seq,
                    "local_revision": true,
                    "intent": out.intent,
                    "guidance": out.guidance,
                    "ack": out.ack,
                    "updated_preferences": out.updated_preferences,
                    "review": {
                        "round": 0,
                        "total_revisions": 0,
                        "summary": out.ack,
                        "local_revision": true,
                    }
                }),
            })
        }
        Err(e) => {
            emit_phase(&app, "");
            Err(e)
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_grade(
    app: tauri::AppHandle,
    payload: serde_json::Value,
    hints_used: Option<u32>,
) -> Result<agent_flow::AgentGradeView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let mut sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let mut pending = agent_flow::load_pending(&direction)
        .ok_or_else(|| "当前没有待批改的学习步骤".to_string())?;
    if payload.is_null() {
        return Err("提交内容为空".into());
    }
    let hints = hints_used.unwrap_or(pending.hints_used).min(pending.manifest
        .get("hints")
        .and_then(|v| v.as_array())
        .map(|a| a.len() as u32)
        .unwrap_or(0));
    let token = begin_request("agent_grade");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    emit_phase(&app, "教练正在批改…");
    let res = agent_flow::run_grader(
        &client,
        &mut budget,
        &direction,
        &mut pending,
        &mut sess,
        &payload,
        hints,
        &token,
    )
    .await;
    end_request(&token);
    emit_phase(&app, "");
    match res {
        Ok(out) => Ok(agent_flow::grade_view_from_outcome(&out)),
        Err(e) => Err(e),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_hint(index: u32) -> Result<agent_flow::AgentHintView, String> {
    let direction = agent_active_direction()?;
    let mut sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let mut pending = agent_flow::load_pending(&direction)
        .ok_or_else(|| "当前没有学习步骤".to_string())?;
    let view = agent_flow::hint_for_pending(&direction, index, &mut sess, &mut pending);
    agent_flow::save_session(&sess)?;
    Ok(view)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_request_review(
    app: tauri::AppHandle,
) -> Result<agent_flow::AgentReviewView, String> {
    let direction = agent_active_direction()?;
    let provider = agent_provider()?;
    let mut sess = agent_flow::load_session(&direction)
        .ok_or_else(|| "还没有学习会话".to_string())?;
    let mut pending = agent_flow::load_pending(&direction)
        .ok_or_else(|| "当前没有学习步骤".to_string())?;
    let token = begin_request("agent_request_review");
    let mut budget = agent_flow::AgentBudget::standard();
    let client = agent_flow::RealRoleClient { provider };
    emit_phase(&app, "正在生成复盘…");
    let res = agent_flow::run_review_explanation(
        &client,
        &mut budget,
        &direction,
        &mut pending,
        &mut sess,
        &token,
    )
    .await;
    end_request(&token);
    emit_phase(&app, "");
    res
}

// ---------------------------------------------------------------- 窗口几何 / 状态

fn window(app: &tauri::AppHandle, label: &str) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(label)
}

fn is_visible(w: &tauri::WebviewWindow) -> bool {
    w.is_visible().unwrap_or(false)
}

// ---------------------------------------------------------------- 黑板窗口几何持久化

/// 黑板窗口最小尺寸（逻辑像素），与 main.rs 的 min_inner_size 保持一致。
pub const BOARD_MIN_WIDTH: f64 = 760.0;
pub const BOARD_MIN_HEIGHT: f64 = 600.0;
pub const BOARD_DEFAULT_WIDTH: f64 = 1180.0;
pub const BOARD_DEFAULT_HEIGHT: f64 = 760.0;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoardGeometry {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

static BOARD_GEOM_SAVED_MS: AtomicU64 = AtomicU64::new(0);

pub fn board_geometry_path() -> std::path::PathBuf {
    state::root_dir().join("window-board.json")
}

pub fn load_board_geometry() -> Option<BoardGeometry> {
    let raw = std::fs::read_to_string(board_geometry_path()).ok()?;
    let g: BoardGeometry = serde_json::from_str(&raw).ok()?;
    if g.x.is_finite() && g.y.is_finite() && g.w.is_finite() && g.h.is_finite() && g.w > 0.0 && g.h > 0.0 {
        Some(g)
    } else {
        None
    }
}

fn save_board_geometry(g: BoardGeometry) {
    if let Ok(body) = serde_json::to_string_pretty(&g) {
        let _ = state::atomic_write(&board_geometry_path(), body.as_bytes());
    }
}

fn logical_monitor_rects(app: &tauri::AppHandle) -> Vec<(f64, f64, f64, f64)> {
    app.available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let sc = m.scale_factor().max(0.1);
            let p = m.position();
            let s = m.size();
            (p.x as f64 / sc, p.y as f64 / sc, s.width as f64 / sc, s.height as f64 / sc)
        })
        .collect()
}

/// 把恢复的窗口几何夹到当前显示器可见范围，并保证不小于最小尺寸。
pub fn sanitize_board_geometry(
    g: BoardGeometry,
    monitors: &[(f64, f64, f64, f64)],
) -> Option<BoardGeometry> {
    if !g.x.is_finite() || !g.y.is_finite() || !g.w.is_finite() || !g.h.is_finite() || g.w <= 0.0 || g.h <= 0.0 {
        return None;
    }
    let min_w = BOARD_MIN_WIDTH;
    let min_h = BOARD_MIN_HEIGHT;
    if monitors.is_empty() {
        return Some(BoardGeometry { x: g.x, y: g.y, w: g.w.max(min_w), h: g.h.max(min_h) });
    }
    let cx = g.x + g.w / 2.0;
    let cy = g.y + g.h / 2.0;
    let mut best_i = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for (i, (mx, my, mw, mh)) in monitors.iter().enumerate() {
        let ix = ((g.x + g.w).min(mx + mw) - g.x.max(*mx)).max(0.0);
        let iy = ((g.y + g.h).min(my + mh) - g.y.max(*my)).max(0.0);
        let inter = ix * iy;
        let ddx = cx - (mx + mw / 2.0);
        let ddy = cy - (my + mh / 2.0);
        let score = if inter > 0.0 { 1e15 + inter } else { -(ddx * ddx + ddy * ddy) };
        if score > best_score {
            best_score = score;
            best_i = i;
        }
    }
    let (mx, my, mw, mh) = monitors[best_i];
    let avail_w = (mw - 24.0).max(min_w);
    let avail_h = (mh - 24.0).max(min_h);
    let w = g.w.max(min_w).min(avail_w);
    let h = g.h.max(min_h).min(avail_h);
    let min_x = mx + 12.0;
    let max_x = (mx + mw - 12.0 - w).max(min_x);
    let min_y = my + 12.0;
    let max_y = (my + mh - 12.0 - h).max(min_y);
    Some(BoardGeometry { x: g.x.clamp(min_x, max_x), y: g.y.clamp(min_y, max_y), w, h })
}

pub fn restore_board_geometry(app: &tauri::AppHandle) -> Option<BoardGeometry> {
    let g = load_board_geometry()?;
    sanitize_board_geometry(g, &logical_monitor_rects(app))
}

/// 窗口移动/缩放事件里节流保存，避免拖动时高频落盘。
pub fn observe_board_window(
    label: &str,
    scale: f64,
    pos: (i32, i32),
    size: (u32, u32),
    maximized: bool,
    minimized: bool,
) {
    if label != "board" || maximized || minimized || size.0 == 0 || size.1 == 0 {
        return;
    }
    let sc = if scale.is_finite() && scale > 0.1 { scale } else { 1.0 };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let last = BOARD_GEOM_SAVED_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 180 {
        return;
    }
    BOARD_GEOM_SAVED_MS.store(now, Ordering::Relaxed);
    save_board_geometry(BoardGeometry {
        x: pos.0 as f64 / sc,
        y: pos.1 as f64 / sc,
        w: size.0 as f64 / sc,
        h: size.1 as f64 / sc,
    });
}

/// 隐藏/退出前强制落盘最终几何，避免节流漏掉最后一次移动。
pub fn save_current_board_geometry(app: &tauri::AppHandle) {
    if let Some(win) = window(app, "board") {
        if win.is_maximized().unwrap_or(false) || win.is_minimized().unwrap_or(false) {
            return;
        }
        let sc = win.scale_factor().unwrap_or(1.0);
        if let (Ok(p), Ok(s)) = (win.outer_position(), win.inner_size()) {
            if s.width > 0 && s.height > 0 {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                BOARD_GEOM_SAVED_MS.store(now, Ordering::Relaxed);
                save_board_geometry(BoardGeometry {
                    x: p.x as f64 / sc,
                    y: p.y as f64 / sc,
                    w: s.width as f64 / sc,
                    h: s.height as f64 / sc,
                });
            }
        }
    }
}

/// 纯几何：给定桌宠圆点中心、屏幕物理矩形、黑板物理尺寸，算 (x, y, w, h)。
fn board_geometry(dot: (i32, i32), screen: (i32, i32, i32, i32), w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (left, top, right, bottom) = screen;
    let w = w.clamp(420, (right - left) - 24);
    let h = h.clamp(200, (bottom - top) - 24);
    let x = (dot.0 + 24 - w).clamp(left + 12, right - 12 - w);
    let y = (dot.1 - 12 - h).clamp(top + 12, bottom - 12 - h);
    (x, y, w, h)
}

fn anchor_board(app: &tauri::AppHandle, w: i32, h: i32) {
    let win = match window(app, "board") {
        Some(v) => v,
        None => return,
    };
    let (mut dot_x, mut dot_y) = (1720, 940);
    if let Some(pet) = window(app, "pet") {
        if let (Ok(p), Ok(s)) = (pet.outer_position(), pet.outer_size()) {
            dot_x = p.x + s.width as i32 / 2;
            dot_y = p.y + s.height as i32 / 2;
        }
    }
    let (x, y, _, _) = board_geometry((dot_x, dot_y), monitor_rect(app), w, h);
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

pub fn place_board(app: &tauri::AppHandle) {
    if let Some(win) = window(app, "board") {
        if let Ok(s) = win.inner_size() {
            anchor_board(app, s.width as i32, s.height as i32);
        }
    }
}

fn monitor_rect(app: &tauri::AppHandle) -> (i32, i32, i32, i32) {
    match app.primary_monitor() {
        Ok(Some(m)) => {
            let p = m.position();
            let s = m.size();
            (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
        }
        _ => (0, 0, 1920, 1080),
    }
}

fn menu_size(app: &tauri::AppHandle, label: &str, dw: i32, dh: i32) -> (i32, i32) {
    window(app, label)
        .and_then(|w| w.inner_size().ok())
        .map(|s| (s.width as i32, s.height as i32))
        .unwrap_or((dw, dh))
}

fn place_menu(app: &tauri::AppHandle, label: &str, by_pet: bool, w: i32, h: i32) {
    let win = match window(app, label) {
        Some(v) => v,
        None => return,
    };
    let (left, top, right, bottom) = monitor_rect(app);
    let mut x = 200;
    let mut y = 200;
    if by_pet {
        if let Some(pet) = window(app, "pet") {
            if let Ok(p) = pet.outer_position() {
                x = p.x - w + 120;
                y = p.y - h - 8;
            }
        }
    } else {
        x = right - w - 18;
        y = bottom - 56 - h;
    }
    let max_x = (right - 8 - w).max(left + 8);
    let max_y = (bottom - 56 - h).max(top + 8);
    x = x.clamp(left + 8, max_x);
    y = y.clamp(top + 8, max_y);
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

#[tauri::command(rename_all = "snake_case")]
pub fn open_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        // Never force the legacy round view on reopen. Frontend restores the current
        // Agent view (plan / progress / active step) or the new-shell home.
        emit_view(&app, "resume");
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        if is_visible(&w) {
            save_current_board_geometry(&app);
            let _ = w.hide();
            return;
        }
        open_board(app);
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        save_current_board_geometry(&app);
        let _ = w.hide();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_providers(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        emit_view(&app, "providers");
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_log_view(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        emit_view(&app, "log");
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_pet_menu(app: tauri::AppHandle) {
    let (w, h) = menu_size(&app, "petMenu", 292, 190);
    place_menu(&app, "petMenu", true, w, h);
    if let Some(w) = window(&app, "petMenu") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    emit_menu_refresh(&app, "petMenu");
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_pet_menu(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "petMenu") {
        let _ = w.hide();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_sys_menu(app: tauri::AppHandle) {
    let (w, h) = menu_size(&app, "sysMenu", 292, 340);
    place_menu(&app, "sysMenu", false, w, h);
    if let Some(w) = window(&app, "sysMenu") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    emit_menu_refresh(&app, "sysMenu");
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_sys_menu(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "sysMenu") {
        let _ = w.hide();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_pet(app: tauri::AppHandle) {
    PET_HIDDEN.store(true, Ordering::Relaxed);
    if let Some(w) = window(&app, "pet") {
        let _ = w.hide();
    }
    let _ = window(&app, "petMenu").map(|w| w.hide());
}

#[tauri::command(rename_all = "snake_case")]
pub fn wake_pet(app: tauri::AppHandle) {
    PET_HIDDEN.store(false, Ordering::Relaxed);
    if let Some(w) = window(&app, "pet") {
        let _ = w.show();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_panel(app: tauri::AppHandle) {
    show_sys_menu(app);
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_panel(app: tauri::AppHandle) {
    hide_sys_menu(app);
}

#[tauri::command(rename_all = "snake_case")]
pub fn open_logs() {
    let p = state::logs_dir();
    crate::platform::open_folder(&p);
}

#[tauri::command(rename_all = "snake_case")]
pub fn resize_menu(app: tauri::AppHandle, label: String, w: f64, h: f64) {
    let w = w.clamp(240.0, 420.0);
    let h = h.clamp(160.0, 720.0);
    let (pw, ph) = if let Some(win) = window(&app, &label) {
        let _ = win.set_size(tauri::LogicalSize::new(w, h));
        win.inner_size()
            .ok()
            .map(|s| (s.width as i32, s.height as i32))
            .unwrap_or((w as i32, h as i32))
    } else {
        (w as i32, h as i32)
    };
    place_menu(&app, &label, label == "petMenu", pw, ph);
}

#[tauri::command(rename_all = "snake_case")]
pub fn resize_board(app: tauri::AppHandle, w: f64, h: f64) {
    if let Some(win) = window(&app, "board") {
        let lw = w.max(BOARD_MIN_WIDTH).min(2400.0);
        let lh = h.max(BOARD_MIN_HEIGHT).min(1600.0);
        let scale = win.scale_factor().unwrap_or(1.0);
        let (pw, ph) = ((lw * scale) as i32, (lh * scale) as i32);
        if let Ok(cur) = win.inner_size() {
            if (cur.width as i32 - pw).abs() < 2 && (cur.height as i32 - ph).abs() < 4 {
                return;
            }
        }
        let _ = win.set_size(tauri::LogicalSize::new(lw, lh));
        // 保留用户拖动后的位置：只在新尺寸越出显示器时夹回可见区域，不再重新吸附到桌宠。
        if let Ok(p) = win.outer_position() {
            if let Some(g) = sanitize_board_geometry(
                BoardGeometry { x: p.x as f64 / scale, y: p.y as f64 / scale, w: lw, h: lh },
                &logical_monitor_rects(&app),
            ) {
                let nx = (g.x * scale).round() as i32;
                let ny = (g.y * scale).round() as i32;
                if nx != p.x || ny != p.y {
                    let _ = win.set_position(tauri::PhysicalPosition::new(nx, ny));
                }
            }
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn ui_error(stage: String, message: String) {
    state::trace("ui.error", false, 0, &format!("{} · {}", stage, short_note(&message)));
}

fn short_note(s: &str) -> String {
    s.chars().take(180).collect::<String>().replace('\n', " / ")
}

#[tauri::command(rename_all = "snake_case")]
pub fn quit(app: tauri::AppHandle) {
    cancel_inflight();
    // Remove the tray immediately (Windows can otherwise leave a ghost icon until hover),
    // hide all auxiliary windows, then let Tauri tear down WebView2 and exit cleanly.
    if let Some(tray) = app.tray_by_id(crate::TRAY_ID) {
        let _ = tray.set_visible(false);
    }
    let _ = app.remove_tray_by_id(crate::TRAY_ID);
    save_current_board_geometry(&app);
    for (_label, w) in app.webview_windows() {
        let _ = w.hide();
    }
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tauri::async_runtime::block_on;

    const SCREEN: (i32, i32, i32, i32) = (0, 0, 1920, 1080);
    const DOT: (i32, i32) = (1756, 926);

    #[test]
    fn ipc_command_metadata_keys_are_snake_case() {
        let sub = tauri::command_metadata!(submit_round);
        assert!(sub.arguments.contains(&"self_note"), "实际参数键: {:?}", sub.arguments);
        let set = tauri::command_metadata!(set_settings);
        for k in ["api_key", "base_url", "model", "quality_model"] {
            assert!(set.arguments.contains(&k), "{} 缺失，实际: {:?}", k, set.arguments);
        }
        assert!(!set.arguments.contains(&"apiKey"));
        let save = tauri::command_metadata!(save_provider);
        for k in ["base_url", "quality_model", "api_key", "clear_key", "make_active"] {
            assert!(save.arguments.contains(&k), "{} 缺失，实际: {:?}", k, save.arguments);
        }
        let hint = tauri::command_metadata!(request_hint);
        for k in ["level", "task", "control"] {
            assert!(hint.arguments.contains(&k), "request_hint 缺少 {}: {:?}", k, hint.arguments);
        }
        assert!(
            !hint.arguments.iter().any(|k| k.contains("budget") || k.contains("policy")),
            "D5 策略预算由本地代码硬控，IPC 不允许 UI/模型传预算: {:?}",
            hint.arguments
        );
        let review = tauri::command_metadata!(request_review);
        assert!(review.arguments.contains(&"task"), "request_review 缺少 task: {:?}", review.arguments);
        let ren = tauri::command_metadata!(rename_misconception);
        for k in ["direction", "old_tag", "new_tag"] {
            assert!(ren.arguments.contains(&k), "rename_misconception 缺少 {}: {:?}", k, ren.arguments);
        }
        let rm = tauri::command_metadata!(remove_misconception);
        for k in ["direction", "tag"] {
            assert!(rm.arguments.contains(&k), "remove_misconception 缺少 {}: {:?}", k, rm.arguments);
        }
        let rep = tauri::command_metadata!(generate_report);
        assert!(rep.arguments.contains(&"direction"), "generate_report 缺少 direction: {:?}", rep.arguments);
        let regen = tauri::command_metadata!(regenerate_review);
        assert!(regen.arguments.contains(&"task"), "regenerate_review 缺少 task: {:?}", regen.arguments);
        let restore = tauri::command_metadata!(restore_misconception);
        for k in ["direction", "tag"] {
            assert!(restore.arguments.contains(&k), "restore_misconception 缺少 {}: {:?}", k, restore.arguments);
        }
        let imp = tauri::command_metadata!(import_data);
        for k in ["path", "confirm"] {
            assert!(imp.arguments.contains(&k), "import_data 缺少 {}: {:?}", k, imp.arguments);
        }
        let exp = tauri::command_metadata!(export_data);
        assert!(exp.arguments.contains(&"path"), "export_data 缺少 path: {:?}", exp.arguments);
        let gr = tauri::command_metadata!(get_round);
        assert!(gr.arguments.contains(&"fresh"), "get_round 缺少 fresh: {:?}", gr.arguments);
    }

    #[test]
    fn ipc_contract_is_snake_case_on_both_sides() {
        let src = std::fs::read_to_string("src/commands.rs").unwrap();
        assert!(
            src.matches("rename_all = \"snake_case\"").count() >= 30,
            "所有命令都必须显式声明 snake_case 契约"
        );
        let front = std::fs::read_to_string("../frontend/board.html").unwrap()
            + &std::fs::read_to_string("../frontend/panel.html").unwrap();
        for k in ["self_note", "api_key", "base_url", "quality_model"] {
            assert!(front.contains(k), "前端缺少参数 {}", k);
        }
        assert!(!front.contains("selfNote") && !front.contains("apiKey"),
            "前端不该出现 camelCase 参数");
    }

    #[test]
    fn board_is_anchored_to_the_dot_not_the_top_left() {
        let (x, y, w, h) = board_geometry(DOT, SCREEN, 682, 369);
        assert_eq!((x, y, w, h), (1098, 545, 682, 369));
        assert!(x > 200 && y > 100, "must not sit in the top-left corner");
        assert_eq!(DOT.1 - 12 - h, y, "bottom edge sits 12px above the dot");
        assert_eq!(x + w - DOT.0, 24, "right edge sits 24px right of the dot");
        assert!(x >= 0 && y >= 0 && x + w <= 1920 && y + h <= 1080);
    }

    #[test]
    fn board_clamps_oversized_content_into_the_screen() {
        let (x, y, w, h) = board_geometry(DOT, SCREEN, 2000, 1200);
        assert_eq!(w, 1896);
        assert_eq!(h, 1056);
        assert!(x >= 12 && y >= 12 && x + w <= 1908 && y + h <= 1068);
    }

    #[test]
    fn board_follows_a_dragged_pet_and_stays_inside() {
        let (x, y, w, h) = board_geometry((240, 200), SCREEN, 682, 369);
        assert!(x >= 12 && y >= 12 && x + w <= 1908 && y + h <= 1068);
        assert_eq!(y, 12, "clamped to the top edge");
        let (x2, _, _, _) = board_geometry((1880, 1040), SCREEN, 682, 369);
        assert!(x2 + 682 <= 1908);
    }

    #[test]
    fn board_window_geometry_clamps_to_monitor_and_min_size() {
        let monitors = vec![(0.0, 0.0, 1920.0, 1040.0)];
        let g = sanitize_board_geometry(
            BoardGeometry { x: -9000.0, y: 9000.0, w: 300.0, h: 100.0 },
            &monitors,
        )
        .expect("valid geometry");
        assert_eq!((g.w, g.h), (BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT));
        assert!(g.x >= 12.0 && g.x + g.w <= 1908.0, "x clamped inside monitor: {:?}", g);
        assert!(g.y >= 12.0 && g.y + g.h <= 1028.0, "y clamped inside monitor: {:?}", g);

        let multi = vec![(0.0, 0.0, 1920.0, 1040.0), (1920.0, 0.0, 2560.0, 1400.0)];
        let g2 = sanitize_board_geometry(
            BoardGeometry { x: 2200.0, y: 120.0, w: 1180.0, h: 760.0 },
            &multi,
        )
        .expect("valid geometry");
        assert_eq!((g2.x, g2.y, g2.w, g2.h), (2200.0, 120.0, 1180.0, 760.0));
        assert!(sanitize_board_geometry(BoardGeometry { x: 0.0, y: 0.0, w: f64::NAN, h: 600.0 }, &monitors).is_none());
    }

    #[test]
    fn board_window_chrome_contracts_drag_resize_min_size_and_no_outer_shadow() {
        let main = include_str!("main.rs");
        let board_start = main.find("WebviewWindowBuilder::new(app, \"board\"").expect("board builder");
        let board_end = main[board_start..].find("WebviewWindowBuilder::new(app, \"petMenu\"").map(|i| board_start + i).unwrap_or(main.len());
        let board = &main[board_start..board_end];
        for needle in [
            ".transparent(true)",
            ".decorations(false)",
            ".shadow(false)",
            ".resizable(true)",
            ".min_inner_size(760.0, 600.0)",
        ] {
            assert!(board.contains(needle), "board window builder missing {}:
{}", needle, board);
        }
        let caps = std::fs::read_to_string("capabilities/default.json").expect("capabilities");
        assert!(caps.contains("core:window:allow-start-dragging"));
        assert!(caps.contains("core:window:allow-start-resize-dragging"));

        let html = include_str!("../../frontend/board.html");
        assert!(html.contains("data-tauri-drag-region=\"deep\""), "board topbars must be draggable");
        for dir in ["North", "South", "East", "West", "NorthEast", "NorthWest", "SouthEast", "SouthWest"] {
            assert!(html.contains(&format!("data-resize-dir=\"{}\"", dir)), "missing resize handle {}", dir);
        }
        assert!(html.contains("start_resize_dragging") || html.contains("startResizeDragging"));
        assert!(!html.contains("box-shadow:var(--sp-shadow-window"), "no exterior window shadow");
        let agent = include_str!("../../frontend/agent.js");
        assert!(agent.contains("data-tauri-drag-region=\"deep\""), "agent topbar draggable");
        assert!(!agent.contains("box-shadow:var(--sp-shadow-window"), "no exterior agent window shadow");
        let tokens = include_str!("../../frontend/tokens.css");
        assert!(tokens.contains("--sp-shadow-window: inset"), "window shadow token must be inset-only");
        assert!(!tokens.contains("0 32px 96px"), "old square CSS shadow must be gone");
    }

    fn mock_401(_base_path: &str) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let body = "{\"error\":\"bad key\"}";
                let out = format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(), body
                );
                let _ = stream.write_all(out.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{}", port), h)
    }

    #[test]
    fn judge_failure_keeps_answer_and_does_not_advance_map() {
        let (_g, _d) = state::test_root("judge-fail");
        clear_round_cache();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        state::set_current("围棋");
        let (base, _h) = mock_401("");
        state::upsert_provider(None, "Bad", &base, "m", "q", Some("sk-x"), false, true).unwrap();
        let control = serde_json::json!({"type":"text"});
        let token = CancelToken::new();
        let view = block_on(submit_core("围棋", "数气", "答案", "", Some(control), &token)).unwrap();
        assert!(view.judge_failed);
        assert_eq!(view.status, "judge_failed");
        assert_eq!(view.feedback, "点评未生成，已保留你的作答");
        assert!(!view.passed);
        assert!(view.message.contains("HTTP 401"));
        let log = state::parse_log("围棋");
        assert_eq!(log.rounds.len(), 0, "点评失败不得记入一轮");
        assert_eq!(log.items[0].state, " ", "点评失败不得推进地图项");
        assert_eq!(log.items[1].state, " ");
        assert_eq!(state::next_item("围棋").unwrap().0, 0);
        // trace 里有 error 记录
        let trace = std::fs::read_to_string(state::root_dir().join("trace.jsonl")).unwrap();
        let last: serde_json::Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "judge");
        assert_eq!(last["result"], "error");
        assert!(!last["error"].as_str().unwrap_or("").is_empty());
    }

    #[test]
    fn offline_self_eval_is_labelled_and_never_counts_as_verdict() {
        let (_g, _d) = state::test_root("offline-self");
        clear_round_cache();
        state::ensure_direction("写作", "写完一段", &["写开头".into()]).unwrap();
        state::set_current("写作");
        let token = CancelToken::new();
        let view = block_on(submit_core(
            "写作",
            "写开头",
            "我写了一段",
            "",
            Some(serde_json::json!({"type":"text"})),
            &token,
        ))
        .unwrap();
        assert_eq!(view.status, "offline");
        assert!(view.degraded);
        assert!(!view.passed);
        assert!(view.feedback.contains("离线"));
        let log = state::parse_log("写作");
        assert_eq!(log.items[0].state, " ", "离线自评不得推进地图项");
        assert_eq!(log.rounds.len(), 1);
        assert!(log.rounds[0].verdict.contains("离线自评"));
        assert_eq!(log.rounds[0].verifier, "offline-self");
    }

    #[test]
    fn deterministic_board_grades_offline_and_records_verifier_version() {
        let (_g, _d) = state::test_root("offline-board");
        clear_round_cache();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        state::set_current("围棋");
        let control = serde_json::json!({
            "type":"board","size":19,"stones":[],"answer":[[3,3],[9,9]],"multi":true
        });
        let token = CancelToken::new();
        // 错误答案 -> 再练，记录本地判定版本
        let wrong = block_on(submit_core(
            "围棋", "标星位", "D4", "", Some(control.clone()), &token
        ))
        .unwrap();
        assert_eq!(wrong.status, "offline");
        assert!(!wrong.passed);
        assert_eq!(wrong.verifier, "board-v1");
        assert!(wrong.feedback.contains("漏标"));
        let log = state::parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        assert!(log.rounds[0].verdict.contains("board-v1"));
        assert_eq!(log.rounds[0].verifier, "board-v1");
        // 正确答案 -> 过
        let right = block_on(submit_core(
            "围棋", "标星位", "D4 J10", "", Some(control), &token
        ))
        .unwrap();
        assert!(right.passed);
        assert_eq!(right.verdict.contains("过"), true);
        assert_eq!(state::parse_log("围棋").items[0].state, "x");
        let trace = std::fs::read_to_string(state::root_dir().join("trace.jsonl")).unwrap();
        let last: serde_json::Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["verifier"], "board-v1");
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

    fn ok_body(content: &str) -> String {
        serde_json::json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"total_tokens": 2}
        })
        .to_string()
    }

    #[test]
    fn test_connection_checks_both_main_and_quality_models() {
        let (_g, _d) = state::test_root("ping-both");
        let s = state::upsert_provider(
            None,
            "Mock",
            "http://127.0.0.1:1",
            "main-model",
            "quality-model",
            Some("sk-x"),
            false,
            true,
        )
        .unwrap();
        let id = s.providers[0].id.clone();
        let (base, rx) = mock_http(vec![
            ("200 OK", ok_body("OK")),
            ("200 OK", ok_body("OK")),
        ]);
        state::upsert_provider(
            Some(&id), "Mock", &base, "main-model", "quality-model", Some(""), false, true,
        )
        .unwrap();
        let view = block_on(test_connection(None, None, None, None, Some(id.clone())));
        assert!(view.ok, "{}", view.message);
        assert!(view.main_ok && view.quality_ok);
        assert!(view.message.contains("主模型") && view.message.contains("质量模型"), "{}", view.message);
        let r1 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let r2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let both = format!("{} {}", r1, r2);
        assert!(both.contains("\"model\":\"main-model\""), "{}", both);
        assert!(both.contains("\"model\":\"quality-model\""), "{}", both);

        // 主模型可达但质量模型 400：不重试，返回质量模型失败且带可操作提示
        let (base2, _rx2) = mock_http(vec![
            ("200 OK", ok_body("OK")),
            ("400 Bad Request", "{\"error\":\"bad model\"}".into()),
        ]);
        state::upsert_provider(
            Some(&id), "Mock", &base2, "main-model", "quality-model", Some(""), false, true,
        )
        .unwrap();
        let view2 = block_on(test_connection(None, None, None, None, Some(id)));
        assert!(!view2.ok);
        assert!(view2.main_ok, "{}", view2.message);
        assert!(!view2.quality_ok, "{}", view2.message);
        assert!(view2.message.contains("质量模型失败") && view2.message.contains("400"), "{}", view2.message);
    }

    #[test]
    fn hint_and_review_runtime_guards_and_log_persistence() {
        let (_g, _d) = state::test_root("coach-runtime");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        state::set_current("围棋");
        begin_coach_round("围棋", "数气");

        // 1 -> 2 逐级放行，第 3 级硬拒。
        let (delivered, submitted, stored, _policy) = coach_hint_snapshot("围棋", "数气").unwrap();
        assert_eq!(stored, "数气");
        assert!(!submitted);
        assert!(coach::validate_hint_request(1, &delivered, submitted).is_ok());
        let b1 = record_coach_hint(
            "围棋",
            "数气",
            1,
            coach::HintEntry {
                level: 1,
                text: "先数气，别急着落子".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            },
        )
        .unwrap();
        assert_eq!((b1.used, b1.remaining, b1.max), (1, 1, 2));
        let b2 = record_coach_hint(
            "围棋",
            "数气",
            2,
            coach::HintEntry {
                level: 2,
                text: "只数上下左右四个方向".into(),
                source: "offline".into(),
                offline: true,
                leak_filtered: false,
            },
        )
        .unwrap();
        assert_eq!((b2.used, b2.remaining), (2, 0));
        let third = record_coach_hint(
            "围棋",
            "数气",
            3,
            coach::HintEntry {
                level: 3,
                text: "第三条不应写入".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            },
        );
        assert!(third.is_err(), "第 3 级应被硬拒");
        let (_, used, remaining, _max, submitted, _) = coach_hint_view("围棋", "数气");
        assert_eq!((used, remaining, submitted), (2, 0, false));

        // 未提交时复盘硬拒。
        let before = coach_review_snapshot("围棋", "数气").unwrap_err();
        assert!(before.contains("提交"), "{}", before);

        // 离线提交后：提示硬拒、复盘放行，提示写入该轮日志。
        let view = block_on(submit_core(
            "围棋",
            "数气",
            "我的答案",
            "",
            Some(serde_json::json!({"type":"text"})),
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(view.status, "offline");
        let (after_hints, after_submitted, _, _) = coach_hint_snapshot("围棋", "数气").unwrap();
        assert!(after_submitted);
        let after_err = coach::validate_hint_request(1, &after_hints, after_submitted).unwrap_err();
        assert!(after_err.contains("已提交"), "{}", after_err);
        let log = state::parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].hint_count, 2);
        assert_eq!(log.rounds[0].hints.len(), 2);
        assert_eq!(log.rounds[0].hints[1].source, "offline");
        assert_eq!(log.rounds[0].did, "我的答案");

        let (judged, cached) = coach_review_snapshot("围棋", "数气").unwrap();
        assert!(cached.is_none());
        assert_eq!(judged.did, "我的答案");
        assert_eq!(judged.hint_count, 2);
        assert_eq!(judged.feedback, view.feedback);
        state::append_round_review("围棋", "离线复盘（未调用模型）：参考要点：先数气。").unwrap();
        store_coach_review(
            "围棋",
            "数气",
            coach::ReviewOutcome {
                text: "离线复盘（未调用模型）：参考要点：先数气。".into(),
                tokens: 0,
                source: "offline".into(),
                offline: true,
                degraded: true,
                error: "未配置模型".into(),
            },
        );
        let (_, cached2) = coach_review_snapshot("围棋", "数气").unwrap();
        assert!(cached2.is_some());
        assert_eq!(state::parse_log("围棋").rounds[0].review, "离线复盘（未调用模型）：参考要点：先数气。");

        // 切方向/重置后旧轮状态不串用。
        reset_coach();
        assert!(coach_review_snapshot("围棋", "数气").is_err());
    }

    #[test]
    fn request_cancel_aborts_previous_token() {
        let _g = state::test_root("inflight");
        let t1 = begin_request("a");
        assert!(!t1.is_cancelled());
        let t2 = begin_request("b");
        assert!(t1.is_cancelled(), "新请求应取消旧请求");
        assert!(!t2.is_cancelled());
        assert!(cancel_inflight());
        assert!(t2.is_cancelled());
        assert!(!cancel_inflight());
    }

    #[test]
    fn structured_judge_persists_attribution_notebook_and_feed_forward() {
        let (_g, _d) = state::test_root("d2-structured");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("写作", "写完一段", &["写开头".into()]).unwrap();
        state::set_current("写作");
        let content = serde_json::json!({
            "passed": "retry",
            "feedback": "开头没有抓住要写的那件事，先写具体动作。",
            "error_point": "开头第一句写成了抽象评价",
            "misconception": "空泛开头",
            "next_focus": "第一句直接写一个具体动作"
        })
        .to_string();
        let (base, _rx) = mock_http(vec![("200 OK", ok_body(&content))]);
        state::upsert_provider(None, "Mock", &base, "m", "q", Some("sk-x"), false, true).unwrap();
        let view = block_on(submit_core(
            "写作",
            "写开头",
            "我觉得这件事很重要",
            "",
            Some(serde_json::json!({"type":"text"})),
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(view.status, "ok");
        assert!(!view.passed);
        assert_eq!(view.attribution, "structured");
        assert_eq!(view.misconception, "空泛开头");
        assert_eq!(view.error_point, "开头第一句写成了抽象评价");
        assert_eq!(view.next_focus, "第一句直接写一个具体动作");
        let log = state::parse_log("写作");
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].misconception, "空泛开头");
        assert_eq!(log.rounds[0].attribution, "structured");
        let raw = std::fs::read_to_string(state::logs_dir().join("写作.md")).unwrap();
        assert!(raw.contains("- 归因：结构化"), "{}", raw);
        assert!(raw.contains("- 错因：[空泛开头] 开头第一句写成了抽象评价"), "{}", raw);
        assert!(raw.contains("- 下一步：第一句直接写一个具体动作"), "{}", raw);
        let nb = state::notebook_entries("写作");
        assert_eq!(nb.len(), 1);
        assert_eq!((nb[0].tag.as_str(), nb[0].count), ("空泛开头", 1));
        assert!(state::misconception_feed("写作").contains("空泛开头"));

        // 命令层改名/移除返回更新后的 StateView，错因本与 feed 同步变化。
        let sv1 = rename_misconception(Some("写作".into()), "空泛开头".into(), "抽象开头".into()).unwrap();
        assert_eq!(sv1.notebook.len(), 1);
        assert_eq!(sv1.notebook[0].tag, "抽象开头");
        assert_eq!(sv1.notebook[0].count, 1);
        assert!(state::misconception_feed("写作").contains("抽象开头"));
        let sv2 = remove_misconception(Some("写作".into()), "抽象开头".into()).unwrap();
        assert!(sv2.notebook.is_empty());
        assert_eq!(state::misconception_feed("写作"), "");
        // 轮次日志仍保留原始标签。
        assert_eq!(state::parse_log("写作").rounds[0].misconception, "空泛开头");
    }

    #[test]
    fn local_verifier_verdict_precedes_conflicting_llm_json_verdict() {
        let (_g, _d) = state::test_root("d2-verdict-precedence");
        clear_round_cache();
        reset_coach();
        // 1) 本地判错，模型说 pass -> passed 仍是 false。
        let pass_json = serde_json::json!({
            "passed": "pass",
            "feedback": "看起来标对了。",
            "error_point": "漏标 C3",
            "misconception": "坐标错",
            "next_focus": "看清坐标再标"
        })
        .to_string();
        let (base, _rx) = mock_http(vec![("200 OK", ok_body(&pass_json))]);
        state::upsert_provider(None, "Mock", &base, "m", "q", Some("sk-x"), false, true).unwrap();
        state::ensure_direction("围棋", "能下完一盘", &["标星位".into()]).unwrap();
        state::set_current("围棋");
        let board = serde_json::json!({"type":"board","size":5,"stones":[],"answer":[[2,2]],"multi":false});
        let wrong = block_on(submit_core("围棋", "标星位", "A1", "", Some(board), &CancelToken::new())).unwrap();
        assert!(!wrong.passed, "本地 verifier 判错，LLM pass 不得覆盖");
        assert_eq!(wrong.verifier, "board-v1");
        assert_eq!(wrong.attribution, "structured");
        assert_eq!(wrong.misconception, "坐标错");
        let log = state::parse_log("围棋");
        assert!(log.rounds[0].verdict.contains("再练"));
        assert_eq!(log.items[0].state, "·");

        // 2) 本地判对，模型说 retry -> passed 仍是 true。
        let retry_json = serde_json::json!({
            "passed": "retry",
            "feedback": "选得不够稳。",
            "error_point": "",
            "misconception": "",
            "next_focus": "保持"
        })
        .to_string();
        let (base2, _rx2) = mock_http(vec![("200 OK", ok_body(&retry_json))]);
        state::upsert_provider(None, "Mock2", &base2, "m", "q", Some("sk-x"), false, true).unwrap();
        state::ensure_direction("围棋二", "能选对一手", &["选一手".into()]).unwrap();
        state::set_current("围棋二");
        let choice = serde_json::json!({"type":"choice","options":["甲","乙"],"answer":"乙"});
        let right = block_on(submit_core("围棋二", "选一手", "乙", "", Some(choice), &CancelToken::new())).unwrap();
        assert!(right.passed, "本地 verifier 判对，LLM retry 不得覆盖");
        assert_eq!(right.verifier, "choice-v1");
        let log2 = state::parse_log("围棋二");
        assert!(log2.rounds[0].verdict.contains("过"));
        assert_eq!(log2.items[0].state, "x");
        // 通过且空误解：不进入错因本。
        assert!(state::notebook_entries("围棋二").is_empty());
    }

    #[test]
    fn unstructured_and_offline_judge_are_labelled_without_fake_misconception() {
        let (_g, _d) = state::test_root("d2-degrade");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("表达", "说清一件事", &["说开头".into()]).unwrap();
        state::set_current("表达");
        let (base, _rx) = mock_http(vec![("200 OK", ok_body("第 1 句太抽象，没写具体动作。\n再练"))]);
        state::upsert_provider(None, "Mock", &base, "m", "q", Some("sk-x"), false, true).unwrap();
        let v = block_on(submit_core(
            "表达",
            "说开头",
            "我写了一段",
            "",
            Some(serde_json::json!({"type":"text"})),
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(v.status, "ok");
        assert_eq!(v.attribution, "unavailable");
        assert!(v.misconception.is_empty() && v.error_point.is_empty() && v.next_focus.is_empty());
        assert!(v.feedback.contains("第 1 句太抽象"));
        assert!(state::notebook_entries("表达").is_empty());
        let raw = std::fs::read_to_string(state::logs_dir().join("表达.md")).unwrap();
        assert!(raw.contains("- 归因：未结构化"), "{}", raw);

        // 离线下线（本地判定/离线自评）只写离线标记，不生成误解标签。
        state::ensure_direction("离线二", "目标", &["题".into()]).unwrap();
        state::set_current("离线二");
        let s = state::settings();
        let id = s.active_provider_id.clone();
        state::upsert_provider(
            Some(&id),
            "Offline",
            "https://api.deepseek.com",
            "m",
            "q",
            Some(""),
            true,
            true,
        )
        .unwrap();
        let off = block_on(submit_core(
            "离线二",
            "题",
            "我的答案",
            "",
            Some(serde_json::json!({"type":"text"})),
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(off.status, "offline");
        assert_eq!(off.attribution, "offline");
        assert!(off.misconception.is_empty());
        assert!(state::notebook_entries("离线二").is_empty());
        let raw2 = std::fs::read_to_string(state::logs_dir().join("离线二.md")).unwrap();
        assert!(raw2.contains("- 归因：离线未归因"), "{}", raw2);
    }

    #[test]
    fn pending_round_restart_preserves_budget_hints_submitted_review_and_clears_on_fresh() {
        let (_g, _d) = state::test_root("pending-restart");
        clear_round_cache();
        reset_coach_memory();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        state::set_current("围棋");
        begin_coach_round("围棋", "数气");
        record_coach_hint(
            "围棋",
            "数气",
            1,
            coach::HintEntry {
                level: 1,
                text: "先数气".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            },
        )
        .unwrap();

        // 模拟应用重启：只清内存，磁盘 pending 保留。
        reset_coach_memory();
        let (hints, submitted, stored_task, _) = coach_hint_snapshot("围棋", "数气").unwrap();
        assert_eq!(stored_task, "数气");
        assert!(!submitted);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].text, "先数气");
        let (_, used, remaining, _max, _, _) = coach_hint_view("围棋", "数气");
        assert_eq!((used, remaining), (1, 1));
        record_coach_hint(
            "围棋",
            "数气",
            2,
            coach::HintEntry {
                level: 2,
                text: "按四个方向数".into(),
                source: "offline".into(),
                offline: true,
                leak_filtered: false,
            },
        )
        .unwrap();
        reset_coach_memory();
        let (_, used, remaining, _max, _, _) = coach_hint_view("围棋", "数气");
        assert_eq!((used, remaining), (2, 0));

        // 离线提交：md 按今天格式写 提示 2 级 + 提示行；pending 保留 submitted/judged/feedback。
        let view = block_on(submit_core(
            "围棋",
            "数气",
            "我的答案",
            "",
            Some(serde_json::json!({"type":"text"})),
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(view.status, "offline");
        let log = state::parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].hint_count, 2);
        assert_eq!(log.rounds[0].hints.len(), 2);
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert!(raw.contains("- 提示：2 级"), "{}", raw);
        assert!(raw.contains("- 提示 1：先数气"), "{}", raw);
        assert!(raw.contains("- 提示 2（离线）：按四个方向数"), "{}", raw);

        reset_coach_memory();
        let (hints2, submitted2, _, _) = coach_hint_snapshot("围棋", "数气").unwrap();
        assert!(submitted2);
        assert_eq!(hints2.len(), 2);
        let blocked = coach::validate_hint_request(1, &hints2, submitted2).unwrap_err();
        assert!(blocked.contains("已提交"), "{}", blocked);
        let (judged, cached) = coach_review_snapshot("围棋", "数气").unwrap();
        assert!(cached.is_none());
        assert_eq!(judged.did, "我的答案");
        assert_eq!(judged.hint_count, 2);

        // get_round 重启恢复同一未完成题目 + 已提交反馈/提示状态（不重新出题）。
        reset_coach_memory();
        let rv = block_on(get_round_impl(&CancelToken::new(), false)).unwrap();
        assert_eq!(rv.task, "数气");
        assert_eq!(rv.hint_used, 2);
        assert_eq!(rv.hint_remaining, 0);
        assert!(rv.hint_submitted);
        assert_eq!(rv.hints.len(), 2);
        assert_eq!(rv.resumed_did, "我的答案");
        let rf = rv.resumed_feedback.expect("应恢复已提交点评");
        assert_eq!(rf.status, "offline");
        assert_eq!(rf.verdict, view.verdict);

        // 复盘生成 + 重启后仍恢复。
        state::append_round_review("围棋", "离线复盘（未调用模型）：参考要点：先数气。").unwrap();
        store_coach_review(
            "围棋",
            "数气",
            coach::ReviewOutcome {
                text: "离线复盘（未调用模型）：参考要点：先数气。".into(),
                tokens: 0,
                source: "offline".into(),
                offline: true,
                degraded: true,
                error: "未配置模型".into(),
            },
        );
        reset_coach_memory();
        let (_, cached2) = coach_review_snapshot("围棋", "数气").unwrap();
        assert!(cached2.is_some());
        let rv2 = block_on(get_round_impl(&CancelToken::new(), false)).unwrap();
        assert!(rv2.resumed_review.is_some());
        assert!(rv2.resumed_review.unwrap().text.contains("离线复盘"));

        // 下一题明确清 pending 并生成全新一轮（没有旧提示/提交状态）。
        let rv3 = block_on(get_round_impl(&CancelToken::new(), true)).unwrap();
        assert!(!rv3.hint_submitted);
        assert_eq!(rv3.hint_used, 0);
        assert!(rv3.resumed_feedback.is_none());
        let pending = state::load_pending("围棋").unwrap();
        assert_eq!(pending.hints.len(), 0);
        assert!(!pending.submitted);
        assert!(pending.judged.is_none());
    }

    #[test]
    fn regenerate_review_keeps_previous_on_failure_and_replaces_md_line_on_success() {
        let (_g, d) = state::test_root("review-regenerate");
        clear_round_cache();
        reset_coach_memory();
        state::ensure_direction("围棋", "能下完一盘", &["标星位".into()]).unwrap();
        state::set_current("围棋");
        state::append_round_meta(
            "围棋",
            "标星位",
            "D4",
            "原点评保持不动",
            "再练（模型判定）",
            "llm-v1",
        )
        .unwrap();
        state::append_round_review("围棋", "第一版复盘").unwrap();
        begin_coach_round("围棋", "标星位");
        mark_coach_judged(
            "围棋",
            coach::JudgedRound {
                direction: "围棋".into(),
                goal: "能下完一盘".into(),
                task: "标星位".into(),
                did: "D4".into(),
                feedback: "原点评保持不动".into(),
                verdict: "再练（模型判定）".into(),
                passed: false,
                verifier: "llm-v1".into(),
                control: serde_json::json!({"type":"board","size":5,"answer":[[2,2]]}),
                hint_count: 0,
            },
        );
        store_coach_review(
            "围棋",
            "标星位",
            coach::ReviewOutcome {
                text: "第一版复盘".into(),
                tokens: 0,
                source: "offline".into(),
                offline: true,
                degraded: true,
                error: "未配置模型".into(),
            },
        );

        // 无模型/离线重新生成：保留上一版，明确报错，不破坏 md。
        let kept = block_on(regenerate_review_core("围棋", "标星位", &CancelToken::new())).unwrap();
        assert!(kept.kept_previous && !kept.regenerated);
        assert_eq!(kept.text, "第一版复盘");
        assert!(kept.regenerate_error.contains("未成功"), "{}", kept.regenerate_error);
        let log = state::parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].review, "第一版复盘");

        // 在线重新生成成功：替换该轮 `- 复盘：` 行，不改作答/点评/判定，trace 带 prompt_version。
        let new_text = "重新生成：你漏看了 C3，下次先按行列逐点核对再提交。";
        let (base, rx) = mock_http(vec![("200 OK", ok_body(new_text))]);
        state::upsert_provider(
            None,
            "Mock",
            &base,
            "m",
            "q",
            Some("sk-regen"),
            false,
            true,
        )
        .unwrap();
        let out = block_on(regenerate_review_core("围棋", "标星位", &CancelToken::new())).unwrap();
        assert!(out.regenerated && !out.kept_previous);
        assert!(out.text.contains("C3"), "{}", out.text);
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(req.contains("判后复盘讲解"), "{}", req);
        assert!(req.contains("不要输出新的"), "{}", req);
        assert!(req.contains("不要覆盖或改写学生原作答"), "{}", req);
        assert!(req.contains("C3"), "参考要点应进入 prompt: {}", req);
        let log2 = state::parse_log("围棋");
        assert_eq!(log2.rounds.len(), 1);
        assert!(log2.rounds[0].review.contains("重新生成"));
        assert_eq!(log2.rounds[0].did, "D4");
        assert_eq!(log2.rounds[0].feedback, "原点评保持不动");
        assert!(log2.rounds[0].verdict.contains("再练"));
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert_eq!(raw.matches("- 复盘：").count(), 1, "{}", raw);
        assert!(raw.contains(new_text) || raw.contains("重新生成"), "{}", raw);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: serde_json::Value =
            serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "review");
        assert_eq!(last["result"], "ok");
        assert_eq!(last["prompt_version"], llm::PROMPT_VERSION_REVIEW);
        let (_, cached) = coach_review_snapshot("围棋", "标星位").unwrap();
        assert!(cached.unwrap().text.contains("重新生成"));

        // 取消：返回已取消，保留上一版。
        let token = CancelToken::new();
        token.cancel();
        let e = match block_on(regenerate_review_core("围棋", "标星位", &token)) {
            Err(e) => e,
            Ok(_) => panic!("已取消应返回错误"),
        };
        assert_eq!(e, "已取消");
        assert!(state::parse_log("围棋").rounds[0].review.contains("重新生成"));

        // 模型失败：保留上一版而不是覆盖。
        let (bad, _rx) = mock_http(vec![("401 Unauthorized", "{\"error\":\"bad key\"}".into())]);
        let id = state::settings().active_provider_id.clone();
        state::upsert_provider(Some(&id), "Mock", &bad, "m", "q", Some(""), false, true)
            .unwrap();
        let kept2 = block_on(regenerate_review_core("围棋", "标星位", &CancelToken::new())).unwrap();
        assert!(kept2.kept_previous);
        assert!(kept2.regenerate_error.contains("未成功"), "{}", kept2.regenerate_error);
        assert!(state::parse_log("围棋").rounds[0].review.contains("重新生成"));
        let trace2 = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last2: serde_json::Value =
            serde_json::from_str(trace2.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last2["stage"], "review");
        assert_eq!(last2["result"], "degraded");
        assert_eq!(last2["prompt_version"], llm::PROMPT_VERSION_REVIEW);
    }

    #[test]
    fn restore_misconception_command_brings_tag_back_into_aggregate_points_and_feed() {
        let (_g, _d) = state::test_root("restore-cmd");
        clear_round_cache();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        state::set_current("围棋");
        let attr = |ep: &str| state::RoundAttribution {
            status: "structured".into(),
            error_point: ep.into(),
            misconception: "漏看气".into(),
            next_focus: "按四方向数气".into(),
        };
        state::append_round_with_context(
            "围棋", "数气", "3 口", "漏了右边一路", "再练", "board-v1", &[],
            Some(&attr("漏了右边一路")),
        )
        .unwrap();
        state::append_round_with_context(
            "围棋", "数气2", "2 口", "又漏了右边", "再练", "board-v1", &[],
            Some(&attr("又漏了右边")),
        )
        .unwrap();
        let sv1 = rename_misconception(Some("围棋".into()), "漏看气".into(), "边界漏看".into()).unwrap();
        assert_eq!(sv1.notebook[0].tag, "边界漏看");
        assert_eq!(sv1.notebook[0].count, 2);
        let sv2 = remove_misconception(Some("围棋".into()), "边界漏看".into()).unwrap();
        assert!(sv2.notebook.is_empty());
        assert_eq!(sv2.removed_misconceptions, vec!["边界漏看".to_string()]);
        assert_eq!(state::misconception_feed("围棋"), "");
        assert!(sv2.current_error_points.iter().all(|p| p.tag != "边界漏看"));

        let sv3 = restore_misconception(Some("围棋".into()), "边界漏看".into()).unwrap();
        assert_eq!(sv3.notebook.len(), 1);
        assert_eq!((sv3.notebook[0].tag.as_str(), sv3.notebook[0].count), ("边界漏看", 2));
        assert!(sv3.removed_misconceptions.is_empty());
        assert!(sv3.current_error_points.iter().any(|p| p.tag == "边界漏看"));
        assert!(state::misconception_feed("围棋").contains("边界漏看"));
        // 合并链/轮次原标签保持不变，md 的移除行已删除。
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert!(raw.contains("- 合并：[漏看气] => [边界漏看]"), "{}", raw);
        assert!(!raw.contains("- 移除：[边界漏看]"), "{}", raw);
        assert_eq!(state::parse_log("围棋").rounds[0].misconception, "漏看气");
        assert!(restore_misconception(Some("围棋".into()), "不存在的".into()).is_err());
    }

    #[test]
    fn export_import_commands_custom_path_preview_confirm_and_backup() {
        let (_g, d) = state::test_root("export-import-cmd");
        state::ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        state::append_round_meta("围棋", "数气", "3 口", "旧点评", "再练", "board-v1").unwrap();
        state::upsert_provider(
            None,
            "DeepSeek",
            "https://api.deepseek.com",
            "deepseek-flash",
            "deepseek-flash",
            Some("sk-export-secret"),
            false,
            true,
        )
        .unwrap();
        state::set_current("围棋");

        let def = default_export_path();
        assert!(!def.ends_with("forge-export.zip"), "不应再用固定旧文件名: {}", def);
        let fname = std::path::Path::new(&def).file_name().unwrap().to_string_lossy().to_string();
        assert!(fname.starts_with("sparky-export-") && fname.ends_with(".zip"), "{}", fname);
        assert_eq!(fname.len(), "sparky-export-20261203-100000.zip".len(), "{}", fname);

        let custom = d.join("chosen").join("my-sparky-export.zip");
        let ev = export_data(Some(custom.to_string_lossy().to_string())).unwrap();
        assert_eq!(std::path::PathBuf::from(&ev.path), custom);
        assert!(ev.message.contains("已导出 1 个方向"), "{}", ev.message);
        assert!(ev.message.contains("my-sparky-export.zip"), "{}", ev.message);
        let zip_bytes = std::fs::read(&custom).unwrap();
        assert!(!zip_bytes
            .windows(b"sk-export-secret".len())
            .any(|w| w == b"sk-export-secret"));

        // 当前状态：新增「吉他」+ 给围棋再加一轮（导入后应被替换回包内 1 轮）。
        state::ensure_direction("吉他", "弹一首歌", &["和弦".into()]).unwrap();
        state::append_round_meta("吉他", "和弦", "C", "吉他去留", "过", "llm-v1").unwrap();
        state::append_round_meta("围棋", "第二题", "D4", "新增评", "过", "board-v1").unwrap();
        assert_eq!(state::parse_log("围棋").rounds.len(), 2);

        let preview = import_preview(Some(custom.to_string_lossy().to_string())).unwrap();
        assert_eq!(preview.direction_count, 1);
        assert_eq!(preview.round_count, 1);
        assert_eq!(preview.directions, vec!["围棋".to_string()]);
        assert_eq!(preview.replace_directions, vec!["围棋".to_string()]);
        assert!(preview.new_directions.is_empty());
        assert!(preview.will_replace_existing);

        // 未确认：直接拒绝，不改动数据、不产生备份。
        let backups_dir = d.join("backups");
        let backup_count = || {
            std::fs::read_dir(&backups_dir)
                .map(|rd| rd.flatten().count())
                .unwrap_or(0)
        };
        match import_data(Some(custom.to_string_lossy().to_string()), None) {
            Err(e) => assert!(e.contains("确认"), "{}", e),
            Ok(_) => panic!("未确认导入应被拒绝"),
        }
        match import_data(Some(custom.to_string_lossy().to_string()), Some(false)) {
            Err(e) => assert!(e.contains("确认"), "{}", e),
            Ok(_) => panic!("confirm=false 应被拒绝"),
        }
        assert_eq!(backup_count(), 0);
        assert!(state::direction_exists("吉他"));
        assert_eq!(state::parse_log("围棋").rounds.len(), 2);

        let res = import_data(Some(custom.to_string_lossy().to_string()), Some(true)).unwrap();
        assert_eq!(res.direction_count, 1);
        assert_eq!(res.round_count, 1);
        assert_eq!(res.replaced_directions, vec!["围棋".to_string()]);
        assert_eq!(res.state.active, "围棋");
        assert!(res.message.contains("替换现有方向"), "{}", res.message);
        assert!(res.message.contains("导入前已备份原日志"), "{}", res.message);
        assert_eq!(backup_count(), 1);
        let backup_path = std::path::PathBuf::from(&res.backup_path);
        assert!(backup_path.exists());
        let backup_entries = crate::zipmini::read_zip(&std::fs::read(&backup_path).unwrap()).unwrap();
        assert!(
            backup_entries
                .iter()
                .any(|(n, b)| n == "logs/吉他.md" && String::from_utf8_lossy(b).contains("吉他去留")),
            "备份应包含导入前日志"
        );
        assert!(!state::direction_exists("吉他"));
        assert_eq!(state::parse_log("围棋").rounds.len(), 1);
        // 导出包不含密钥；导入时同一端点沿用本机已有密钥，避免还原备份后变离线。
        assert_eq!(state::settings().providers[0].api_key, "sk-export-secret");
        assert!(state::settings().online());
    }

    #[test]
    fn local_provider_without_key_is_online_in_views_and_test_connection_attempts_request() {
        let (_g, _d) = state::test_root("local-provider-cmd");
        let sv = save_provider(
            None,
            "Local".into(),
            "http://127.0.0.1:11434/v1".into(),
            "qwen2.5:7b".into(),
            "qwen2.5:7b".into(),
            Some("".into()),
            Some(false),
            Some(true),
        )
        .unwrap();
        assert!(sv.has_key && !sv.offline && sv.local_endpoint, "本地无 key 应为在线");
        assert_eq!(sv.providers.len(), 1);
        assert!(sv.providers[0].local_endpoint);
        assert!(!sv.providers[0].has_key, "ProviderView 仍如实显示没有密钥");
        let st = get_state();
        assert!(st.has_key && !st.offline && st.local_endpoint);
        assert_eq!(st.provider_name, "本地");

        // 当前 active 仍是远端带 key 的配置时，新建本地表单测试也不得沿用旧 key。
        state::upsert_provider(
            None,
            "Remote",
            "https://api.deepseek.com",
            "deepseek-flash",
            "deepseek-flash",
            Some("sk-stale"),
            false,
            true,
        )
        .unwrap();
        let (base, rx) = mock_http(vec![("200 OK", ok_body("OK"))]);
        let view = block_on(test_connection(
            None,
            Some(base.clone()),
            Some("qwen2.5:7b".into()),
            Some("qwen2.5:7b".into()),
            None,
        ));
        assert!(view.ok, "{}", view.message);
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!req.to_ascii_lowercase().contains("authorization"), "{}", req);
        // 恢复 active 为本地空 key 配置再继续测已保存配置。
        let local_id = sv.providers[0].id.clone();
        state::set_active_provider(&local_id).unwrap();
        state::upsert_provider(
            Some(&local_id),
            "Local",
            "http://127.0.0.1:11434/v1",
            "qwen2.5:7b",
            "qwen2.5:7b",
            Some(""),
            true,
            true,
        )
        .unwrap();

        // 已保存的本地配置（空 key）按 provider_id 测试也能真实发出请求。
        let id = state::settings().active_provider_id.clone();
        let (base2, rx2) = mock_http(vec![("200 OK", ok_body("OK"))]);
        state::upsert_provider(
            Some(&id),
            "Local",
            &base2,
            "qwen2.5:7b",
            "qwen2.5:7b",
            Some(""),
            false,
            true,
        )
        .unwrap();
        let view2 = block_on(test_connection(None, None, None, None, Some(id)));
        assert!(view2.ok, "{}", view2.message);
        let req2 = rx2.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!req2.to_ascii_lowercase().contains("authorization"), "{}", req2);

        // 远端空 key 仍不可用，配置界面会明确要求密钥。
        let view3 = block_on(test_connection(
            Some("".into()),
            Some("https://api.deepseek.com".into()),
            Some("deepseek-flash".into()),
            Some("deepseek-flash".into()),
            None,
        ));
        assert!(!view3.ok);
        assert!(view3.main_message.contains("密钥"), "{}", view3.main_message);
    }

    #[test]
    fn d4_retry_variant_e2e_offline_log_metadata_and_verifier_precedence() {
        let (_g, _d) = state::test_root("d4-retry-cmd");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("围棋", "能下完一盘", &["标星位".into(), "数气".into(), "落子".into(), "复盘".into()]).unwrap();
        state::set_current("围棋");
        let token = CancelToken::new();
        // 1) 普通轮离线出题，然后本地确定性判错 -> 地图项进入 [·] 再练。
        let first = block_on(get_round_impl(&token, true)).unwrap();
        assert!(first.round_kind.is_empty() && first.variant.is_empty());
        assert_eq!(first.item_index, 0);
        let board = serde_json::json!({"type":"board","size":5,"stones":[],"answer":[[2,2]],"multi":false});
        let wrong = block_on(submit_core("围棋", &first.task, "A1", "", Some(board.clone()), &token)).unwrap();
        assert!(!wrong.passed);
        assert_eq!(wrong.verifier, "board-v1");
        let log1 = state::parse_log("围棋");
        assert_eq!(log1.items[0].state, "·");
        assert_eq!(log1.rounds[0].item_index, Some(0));
        assert_eq!(log1.rounds[0].item_text, "标星位");
        assert!(log1.rounds[0].round_kind.is_empty());
        assert!(log1.rounds[0].control_summary.contains("答案 C3"));

        // 2) 下一轮对同一地图项强制变式；离线用本地兜底变式且明确标注。
        let second = block_on(get_round_impl(&token, true)).unwrap();
        assert_eq!(second.item_index, 0);
        assert_eq!(second.round_kind, state::ROUND_KIND_RETRY);
        assert_eq!(second.variant, state::VARIANT_FALLBACK);
        assert_eq!(second.variant_prompt, llm::PROMPT_VERSION_TASK);
        assert!(second.variant_note.contains("本地兜底变式"));
        assert!(second.task.contains("再练 · 变式"));
        assert_ne!(second.task, first.task, "变式不得静默复用原题面");
        assert_eq!(second.items[0].state, "·", "变式不改变地图三项语义");

        // 3) 变式轮本地判对、模型故意返回 retry -> 仍以本地 verifier 为准；日志记录变式元数据。
        let retry_json = serde_json::json!({
            "passed": "retry",
            "feedback": "看起来标错了，但本地已判对。",
            "error_point": "x",
            "misconception": "坐标顺序",
            "next_focus": "y"
        })
        .to_string();
        let (base, _rx) = mock_http(vec![("200 OK", ok_body(&retry_json))]);
        state::upsert_provider(None, "Mock", &base, "m", "q", Some("sk-x"), false, true).unwrap();
        let right = block_on(submit_core("围棋", &second.task, "C3", "", Some(board), &token)).unwrap();
        assert!(right.status == "ok", "{}", right.status);
        assert!(right.passed, "本地 verifier 判对，变式轮也不得被模型 retry 覆盖");
        assert_eq!(right.verifier, "board-v1");
        let log2 = state::parse_log("围棋");
        assert_eq!(log2.items[0].state, "x");
        let last = log2.rounds.last().unwrap();
        assert_eq!(last.item_index, Some(0));
        assert_eq!(last.round_kind, state::ROUND_KIND_RETRY);
        assert_eq!(last.variant, state::VARIANT_FALLBACK);
        assert_eq!(last.variant_prompt, llm::PROMPT_VERSION_TASK);
        assert!(last.control_summary.contains("答案 C3"));
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert!(raw.contains("- 轮次：再练 · 变式"), "{}", raw);
        assert!(raw.contains(&format!("- 变式：fallback · {}", llm::PROMPT_VERSION_TASK)), "{}", raw);
        assert!(raw.contains("- 地图项：1 · 标星位"), "{}", raw);
    }

    #[test]
    fn d4_consolidation_round_selected_from_log_metadata_keeps_map_counts() {
        let (_g, _d) = state::test_root("d4-consolidation-cmd");
        clear_round_cache();
        reset_coach();
        let items = vec!["标星位".to_string(), "数气".to_string(), "落子".to_string(), "复盘".to_string()];
        state::ensure_direction("围棋", "能下完一盘", &items).unwrap();
        state::set_current("围棋");
        for idx in 0..3 {
            state::mark_item("围棋", idx, true);
            let meta = state::RoundMeta {
                item_index: Some(idx),
                item_text: items[idx].clone(),
                round_kind: String::new(),
                variant: String::new(),
                variant_prompt: String::new(),
                control_summary: "text；开放作答".into(),
                policy_version: "scaffold-v1".into(),
                hint_budget: 2,
                step_id: String::new(),
                unit_id: String::new(),
            };
            state::append_round_with_meta(
                "围棋",
                &format!("首次题{}", idx),
                "答",
                "过",
                "过（模型判定）",
                "llm-v1",
                &[],
                None,
                &meta,
            )
            .unwrap();
        }
        // item0 已通过并隔了 2 轮（item1/item2），应选为巩固变式；地图项数不变。
        let token = CancelToken::new();
        let rv = block_on(get_round_impl(&token, true)).unwrap();
        assert_eq!(rv.item_index, 0);
        assert_eq!(rv.round_kind, state::ROUND_KIND_CONSOLIDATION);
        assert_eq!(rv.variant, state::VARIANT_FALLBACK);
        assert!(rv.task.contains("巩固 · 变式"));
        assert_eq!(rv.items.len(), 4);
        assert_eq!(rv.items[0].state, "x", "巩固题沿用同一地图项进度");
        assert_eq!(rv.done, 3);
        assert_eq!(state::parse_log("围棋").rounds.len(), 3, "出题不写入轮次日志");
    }

    #[test]
    fn d5_consolidation_round_has_budget_one_hard_reject_restart_and_policy_log() {
        let (_g, d) = state::test_root("d5-consolidation-cmd");
        clear_round_cache();
        reset_coach();
        let items = vec!["标星位".to_string(), "数气".to_string(), "落子".to_string()];
        state::ensure_direction("围棋", "能下完一盘", &items).unwrap();
        state::set_current("围棋");
        for idx in 0..3 {
            state::mark_item("围棋", idx, true);
            let meta = state::RoundMeta {
                item_index: Some(idx),
                item_text: items[idx].clone(),
                round_kind: String::new(),
                variant: String::new(),
                variant_prompt: String::new(),
                control_summary: "text；开放作答".into(),
                policy_version: "scaffold-v1".into(),
                hint_budget: 2,
                step_id: String::new(),
                unit_id: String::new(),
            };
            state::append_round_with_meta(
                "围棋",
                &format!("首次题{}", idx),
                "答",
                "过",
                "过（模型判定）",
                "llm-v1",
                &[],
                None,
                &meta,
            )
            .unwrap();
        }
        let token = CancelToken::new();
        let rv = block_on(get_round_impl(&token, true)).unwrap();
        assert_eq!(rv.item_index, 0);
        assert_eq!(rv.round_kind, state::ROUND_KIND_CONSOLIDATION);
        // 已通过项：巩固轮开始时立即降为 1 级预算 + 简明点评档。
        assert_eq!(rv.hint_max, 1);
        assert_eq!(rv.hint_remaining, 1);
        assert_eq!(rv.policy_version, "scaffold-v1");
        assert_eq!(rv.item_state, "x");
        assert_eq!(rv.feedback_tier, "concise");
        let pr = state::load_pending("围棋").unwrap();
        assert_eq!(pr.policy_version, "scaffold-v1");
        assert_eq!(pr.hint_budget, 1);
        assert_eq!(pr.feedback_tier, "concise");

        // 第 1 级允许，第 2 级硬拒；提交后也硬拒。
        let entry = coach::HintEntry {
            level: 1,
            text: "先看星位坐标".into(),
            source: "offline".into(),
            offline: true,
            leak_filtered: false,
        };
        let b = record_coach_hint("围棋", &rv.task, 1, entry).unwrap();
        assert_eq!((b.max, b.used, b.remaining), (1, 1, 0));
        assert_eq!(b.policy_version, "scaffold-v1");
        let err2 = record_coach_hint(
            "围棋",
            &rv.task,
            2,
            coach::HintEntry {
                level: 2,
                text: "不该给".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            },
        )
        .unwrap_err();
        assert!(err2.contains("已通过") && err2.contains("上限为 1 级"), "{}", err2);

        // 模拟重启：只清内存，pending 恢复 1 级预算与已用状态。
        reset_coach_memory();
        let (hints, used, remaining, maxb, _submitted, pv) = coach_hint_view("围棋", &rv.task);
        assert_eq!(hints.len(), 1);
        assert_eq!((used, remaining, maxb), (1, 0, 1));
        assert_eq!(pv, "scaffold-v1");
        let restored = block_on(get_round_impl(&token, false)).unwrap();
        assert_eq!(restored.hint_max, 1);
        assert_eq!(restored.hint_used, 1);
        assert_eq!(restored.hint_remaining, 0);
        assert_eq!(restored.item_state, "x");
        assert_eq!(restored.feedback_tier, "concise");

        // 提交（离线）后 md 记录策略行/提示数，点评按 concise 档本地截断并在视图标记。
        let long_note = format!(
            "{}。{}。{}。",
            "甲".repeat(90),
            "乙".repeat(90),
            "丙".repeat(40)
        );
        let view = block_on(submit_core(
            "围棋",
            &rv.task,
            "我的作答",
            &long_note,
            Some(serde_json::json!({"type":"text"})),
            &token,
        ))
        .unwrap();
        assert_eq!(view.status, "offline");
        assert_eq!(view.policy_version, "scaffold-v1");
        assert_eq!(view.feedback_tier, "concise");
        assert!(view.feedback.chars().count() <= 160, "{}", view.feedback);
        assert!(view.feedback.matches('。').count() <= 2);
        assert!(!view.feedback.contains('丙'));
        let log = state::parse_log("围棋");
        let last = log.rounds.last().unwrap();
        assert_eq!(last.hint_count, 1);
        assert_eq!(last.policy_version, "scaffold-v1");
        assert_eq!(last.hint_budget, 1);
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert!(raw.contains("- 策略：scaffold-v1 · 提示上限 1 级"), "{}", raw);
        assert!(raw.contains("- 提示：1 级"), "{}", raw);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap_or_default();
        assert!(trace.contains("policy=scaffold-v1"), "{}", trace);
        assert!(trace.contains("tier=concise"), "{}", trace);
        // 提交后再要提示硬拒。
        let sub_err = record_coach_hint(
            "围棋",
            &rv.task,
            1,
            coach::HintEntry {
                level: 1,
                text: "x".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            },
        )
        .unwrap_err();
        assert!(sub_err.contains("已提交"), "{}", sub_err);
    }

    #[test]
    fn d5_old_pending_without_policy_defaults_to_two_levels_for_unfinished() {
        let (_g, d) = state::test_root("d5-old-pending");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        state::set_current("围棋");
        let path = state::pending_path("围棋").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = serde_json::json!({
            "direction": "围棋",
            "item_index": 0,
            "task": "数气",
            "look_html": "<p>旧题</p>",
            "control": {"type":"text"},
            "hints": [],
            "submitted": false
        });
        std::fs::write(&path, serde_json::to_string_pretty(&old).unwrap()).unwrap();
        let _ = d;
        let rv = block_on(get_round_impl(&CancelToken::new(), false)).unwrap();
        assert_eq!(rv.task, "数气");
        assert_eq!(rv.hint_max, 2);
        assert_eq!(rv.hint_remaining, 2);
        assert_eq!(rv.policy_version, "scaffold-v1");
        assert_eq!(rv.item_state, " ");
        assert_eq!(rv.feedback_tier, "standard");
        let (_, used, remaining, maxb, _, pv) = coach_hint_view("围棋", "数气");
        assert_eq!((used, remaining, maxb), (0, 2, 2));
        assert_eq!(pv, "scaffold-v1");
    }

    #[test]
    fn failed_requests_show_concise_reason_and_trace_detail_is_redacted_and_capped() {
        let (_g, d) = state::test_root("error-presentation");
        clear_round_cache();
        reset_coach();
        state::ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        state::set_current("围棋");
        let key = "sk-secret-test";
        let body = format!(
            "{{\"error\":{{\"message\":\"invalid key\",\"echo\":\"{}\",\"pad\":\"{}\"}}}}",
            key,
            "y".repeat(400)
        );

        // 普通请求失败路径（judge）：用户只看到归类后的中文原因 + 状态码。
        let (base, _rx) = mock_http(vec![("401 Unauthorized", body.clone())]);
        let s = state::upsert_provider(None, "Bad", &base, "m", "m", Some(key), false, true).unwrap();
        let id = s.providers[0].id.clone();
        let token = CancelToken::new();
        let view = block_on(submit_core(
            "围棋",
            "数气",
            "答案",
            "",
            Some(serde_json::json!({"type":"text"})),
            &token,
        ))
        .unwrap();
        assert!(view.judge_failed);
        assert!(view.message.contains("HTTP 401"), "{}", view.message);
        assert!(view.message.contains("密钥无效或未授权"), "{}", view.message);
        assert!(!view.message.contains('{'), "raw json leaked: {}", view.message);
        assert!(!view.message.contains("invalid key"), "{}", view.message);
        assert!(!view.message.contains(key), "key leaked: {}", view.message);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let ev: serde_json::Value =
            serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        let err = ev["error"].as_str().unwrap_or("");
        assert!(err.chars().count() <= 200, "len={}, err={}", err.chars().count(), err);
        assert!(err.contains("HTTP 401"));
        assert!(!err.contains(key), "trace leaked key: {}", err);
        assert!(err.contains("[REDACTED]"), "trace should record redacted raw detail: {}", err);

        // 测试连接路径：同样只显示简短原因，不把长 JSON 塞进 Toast/面板。
        let (base2, _rx2) = mock_http(vec![("401 Unauthorized", body)]);
        state::upsert_provider(
            Some(&id), "Bad", &base2, "m", "m", Some(""), false, true,
        )
        .unwrap();
        let pv = block_on(test_connection(None, None, None, None, Some(id)));
        assert!(!pv.ok);
        assert!(pv.message.contains("HTTP 401"), "{}", pv.message);
        assert!(pv.message.contains("密钥无效或未授权"), "{}", pv.message);
        assert!(!pv.message.contains('{'), "raw json leaked: {}", pv.message);
        assert!(!pv.message.contains("invalid key"), "{}", pv.message);
        assert!(!pv.message.contains(key), "key leaked: {}", pv.message);
        assert!(pv.main_message.chars().count() < 120, "{}", pv.main_message);
        let trace2 = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let ping_ev = trace2
            .trim()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rev()
            .find(|v| v["stage"] == "ping.main")
            .expect("ping.main trace");
        let perr = ping_ev["error"].as_str().unwrap_or("");
        assert!(perr.chars().count() <= 200, "len={}, err={}", perr.chars().count(), perr);
        assert!(!perr.contains(key), "ping trace leaked key: {}", perr);
        assert!(perr.contains("HTTP 401") && perr.contains("[REDACTED]"), "{}", perr);
    }

    #[test]
    fn menus_refresh_on_show_and_quality_same_main_controls_exist() {
        assert_eq!(MENU_REFRESH_EVENT, "forge-menu-refresh");
        let src = include_str!("commands.rs");
        assert!(src.contains("emit_menu_refresh(&app, \"sysMenu\")"));
        assert!(src.contains("emit_menu_refresh(&app, \"petMenu\")"));
        let panel = include_str!("../../frontend/panel.html");
        let pet = include_str!("../../frontend/pet-menu.html");
        let board = include_str!("../../frontend/board.html");
        let common = include_str!("../../frontend/common.js");
        assert!(common.contains("listen: function"));
        assert!(panel.contains("forge-menu-refresh") && panel.contains("sysMenu"));
        assert!(pet.contains("forge-menu-refresh") && pet.contains("petMenu"));
        assert!(panel.contains("与主模型相同") && panel.contains("data-quality-hint"));
        assert!(board.contains("与主模型相同") && board.contains("data-quality-hint"));
        assert!(
            board.contains("quality_model: 'deepseek-flash'"),
            "默认质量模型保持不变（不改变已有配置），只加清晰提示与一键同主模型"
        );
    }

    #[test]
    fn phase_j_single_track_window_quit_progress_contracts() {
        // Tray native menu + sysMenu + petMenu all expose 退出; quit removes tray and exits.
        let main = include_str!("main.rs");
        assert!(main.contains("tray_quit") && main.contains("\"退出\"") && main.contains("on_menu_event"));
        let panel = include_str!("../../frontend/panel.html");
        let pet_menu = include_str!("../../frontend/pet-menu.html");
        assert!(panel.contains("data-act=\"quit\"") && panel.contains("退出"));
        assert!(pet_menu.contains("data-act=\"quit\"") && pet_menu.contains("退出"));
        let cmd = include_str!("commands.rs");
        assert!(cmd.contains("remove_tray_by_id") && cmd.contains("cancel_inflight()") && cmd.contains("app.exit(0)"));
        // open_board must restore current Agent view, never force legacy round.
        assert!(cmd.contains("emit_view(&app, \"resume\")"));
        assert!(!cmd.contains("emit_view(&app, \"round\")"));

        let board = include_str!("../../frontend/board.html");
        // No hide-on-blur / outside-click / Esc window destruction.
        assert!(!board.contains("if (!document.hasFocus()) call('hide_board')"));
        assert!(!board.contains("if (ev.key === 'Escape') call('hide_board')"));
        assert!(board.contains("LEGACY_COMPAT"));
        assert!(board.contains("restoreNewHome(true)"));

        let agent = include_str!("../../frontend/agent.js");
        // Calm progress (no shimmer skeleton blocks) + calm research status + no legacy fallback button.
        assert!(!agent.contains("ag-shimmer") && !agent.contains("ag-skel") && !agent.contains("@keyframes agsh"));
        assert!(agent.contains("已基于模型知识生成计划（未联网检索）"));
        assert!(agent.contains("已参考联网来源生成计划"));
        assert!(!agent.contains("使用旧版流程") && !agent.contains("用旧版流程继续"));
        assert!(agent.contains("hide-board"));
        // New onboarding/entry goes straight to Agent entry via create_direction + startFlow.
        assert!(agent.contains("data-agent-act=\"start-plan\""));
    }

}
