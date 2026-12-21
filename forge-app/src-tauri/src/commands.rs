use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

use crate::{cancel::CancelToken, coach, llm, state, verifier};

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

/// 当前轮（同一方向、同一题）的提示与判后复盘状态，只在进程内存里，不替代 md 日志。
#[derive(Clone)]
struct CoachRoundState {
    direction: String,
    task: String,
    hints: Vec<coach::HintEntry>,
    submitted: bool,
    judged: Option<coach::JudgedRound>,
    review: Option<coach::ReviewOutcome>,
}

static COACH_ROUND: OnceLock<Mutex<Option<CoachRoundState>>> = OnceLock::new();

fn coach_slot() -> &'static Mutex<Option<CoachRoundState>> {
    COACH_ROUND.get_or_init(|| Mutex::new(None))
}

fn reset_coach() {
    if let Ok(mut g) = coach_slot().lock() {
        *g = None;
    }
}

fn task_matches(stored: &str, arg: &str) -> bool {
    arg.trim().is_empty() || stored == arg.trim()
}

fn begin_coach_round(direction: &str, task: &str) {
    if let Ok(mut g) = coach_slot().lock() {
        *g = Some(CoachRoundState {
            direction: direction.to_string(),
            task: task.trim().to_string(),
            hints: Vec::new(),
            submitted: false,
            judged: None,
            review: None,
        });
    }
}

/// 取当前轮可见的提示预算与已给提示（供 RoundView 回传 UI）。
fn coach_hint_view(direction: &str, task: &str) -> (Vec<coach::HintEntry>, u32, u32, bool) {
    if let Ok(g) = coach_slot().lock() {
        if let Some(s) = g.as_ref() {
            if s.direction == direction && task_matches(&s.task, task) {
                let b = coach::hint_budget(s.hints.len() as u32, s.submitted);
                return (s.hints.clone(), b.used, b.remaining, s.submitted);
            }
        }
    }
    (Vec::new(), 0, coach::MAX_HINT_LEVELS, false)
}

fn coach_hint_snapshot(direction: &str, task: &str) -> Result<(Vec<coach::HintEntry>, bool, String), String> {
    let g = coach_slot().lock().map_err(|_| "提示状态锁定失败".to_string())?;
    let s = g
        .as_ref()
        .filter(|s| s.direction == direction && task_matches(&s.task, task))
        .ok_or_else(|| "当前没有可提示的题目，请先加载题目".to_string())?;
    Ok((s.hints.clone(), s.submitted, s.task.clone()))
}

fn coach_hints_for(direction: &str, task: &str) -> Vec<coach::HintEntry> {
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
    let mut g = coach_slot().lock().map_err(|_| "提示状态锁定失败".to_string())?;
    let s = g
        .as_mut()
        .filter(|s| s.direction == direction && task_matches(&s.task, task))
        .ok_or_else(|| "题目已变化，请重新加载后再试".to_string())?;
    coach::validate_hint_request(level, &s.hints, s.submitted)?;
    s.hints.push(entry);
    Ok(coach::hint_budget(s.hints.len() as u32, s.submitted))
}

fn mark_coach_submitted_attempt(direction: &str, task: &str) {
    if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, task) {
                s.submitted = true;
                s.judged = None;
                s.review = None;
            }
        }
    }
}

fn mark_coach_judged(direction: &str, judged: coach::JudgedRound) {
    if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, &judged.task) {
                s.submitted = true;
                s.judged = Some(judged);
                s.review = None;
                return;
            }
            let hints = s.hints.clone();
            *g = Some(CoachRoundState {
                direction: direction.to_string(),
                task: judged.task.clone(),
                hints,
                submitted: true,
                judged: Some(judged),
                review: None,
            });
        } else {
            *g = Some(CoachRoundState {
                direction: direction.to_string(),
                task: judged.task.clone(),
                hints: Vec::new(),
                submitted: true,
                judged: Some(judged),
                review: None,
            });
        }
    }
}

fn coach_review_snapshot(
    direction: &str,
    task: &str,
) -> Result<(coach::JudgedRound, Option<coach::ReviewOutcome>), String> {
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
    if let Ok(mut g) = coach_slot().lock() {
        if let Some(s) = g.as_mut() {
            if s.direction == direction && task_matches(&s.task, task) {
                s.review = Some(out);
            }
        }
    }
}

fn review_view(out: &coach::ReviewOutcome) -> ReviewView {
    ReviewView {
        text: out.text.clone(),
        source: out.source.clone(),
        offline: out.offline,
        degraded: out.degraded,
        error: out.error.clone(),
        prompt_version: llm::PROMPT_VERSION_REVIEW.to_string(),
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
}

#[derive(Serialize, Clone)]
pub struct RoundView {
    pub active: String,
    pub goal: String,
    pub look_html: String,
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
    /// 本轮提示预算（由 Rust 本地策略硬控，最多 2 级/题）
    pub hint_max: u32,
    pub hint_used: u32,
    pub hint_remaining: u32,
    pub hint_submitted: bool,
    pub hints: Vec<coach::HintEntry>,
    /// 本轮出题已带入的方向错因摘要（feed-forward；空表示无）。
    pub misconception_feed: String,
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
}

#[derive(Serialize)]
pub struct ReviewView {
    pub text: String,
    /// model / offline
    pub source: String,
    pub offline: bool,
    pub degraded: bool,
    pub error: String,
    pub prompt_version: String,
}

#[derive(Serialize)]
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
}

#[derive(Serialize, Clone)]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub quality_model: String,
    pub has_key: bool,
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
            current_error_points: Vec::new(),
            context: state::DirectionContext::default(),
            report: None,
            done: 0,
            total: 0,
            last_note: String::new(),
            has_key: online,
            offline: !online,
            provider_name,
            needs_onboarding,
        };
    }
    let log = state::parse_log(&active);
    let (done, total) = counts(&log.items);
    let notebook = state::notebook_entries(&active);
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
        current_error_points,
        context,
        report,
        done,
        total,
        last_note: log.last_note,
        has_key: online,
        offline: !online,
        provider_name,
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
    }
}

fn emit_view(app: &tauri::AppHandle, v: &str) {
    let _ = app.emit("forge-view", v.to_string());
}

/// 让画布知道后台正在算哪一段，而不是对着一个不动的小框发呆。
fn emit_phase(app: &tauri::AppHandle, p: &str) {
    let _ = app.emit("forge-phase", p.to_string());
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
    state::ensure_direction(&name, &goal, &map)?;
    state::set_current(&name);
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_round(app: tauri::AppHandle) -> Result<RoundView, String> {
    emit_phase(&app, "板书 · 题");
    let token = begin_request("get_round");
    let r = get_round_impl(&token).await;
    end_request(&token);
    emit_phase(&app, "");
    match r {
        Err(e) if e == "已取消" => Err(e),
        other => other,
    }
}

async fn get_round_impl(token: &CancelToken) -> Result<RoundView, String> {
    let active = state::current_direction();
    if active.is_empty() {
        return Err("还没有方向".into());
    }
    let log = state::parse_log(&active);
    let (done, total) = counts(&log.items);
    let empty = RoundView {
        active: active.clone(),
        goal: log.goal.clone(),
        look_html: String::new(),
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
        hint_max: coach::MAX_HINT_LEVELS,
        hint_used: 0,
        hint_remaining: 0,
        hint_submitted: true,
        hints: Vec::new(),
        misconception_feed: String::new(),
    };
    let (idx, item) = match state::next_item(&active) {
        Some(v) => v,
        None => return Ok(empty),
    };
    let key = format!("{}:{}", active, idx);
    if let Ok(g) = round_cache().lock() {
        if let Some((k, t, v)) = g.as_ref() {
            if *k == key && t.elapsed() < ROUND_TTL {
                state::trace_call("round.cache", 0, 0, "", "", "ok", "");
                let mut out = v.clone();
                let (hints, used, remaining, submitted) = coach_hint_view(&active, &out.task);
                out.hints = hints;
                out.hint_used = used;
                out.hint_remaining = remaining;
                out.hint_submitted = submitted;
                return Ok(out);
            }
        }
    }
    let s = state::settings();
    let p = effective_provider(&s);
    let feed = state::misconception_feed(&active);
    let r = llm::make_round_cancellable_with_context(
        &log.goal,
        &item,
        &log.recent.join("\n"),
        &feed,
        &p,
        token,
    )
    .await
    .map_err(|e| e.to_string())?;
    if r.tokens > 0 {
        state::add_usage(r.tokens);
    }
    let degraded = r.degraded();
    begin_coach_round(&active, &r.spec.task);
    let view = RoundView {
        active,
        goal: log.goal,
        look_html: r.spec.look_html,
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
        hint_max: coach::MAX_HINT_LEVELS,
        hint_used: 0,
        hint_remaining: coach::MAX_HINT_LEVELS,
        hint_submitted: false,
        hints: Vec::new(),
        misconception_feed: feed,
    };
    if let Ok(mut g) = round_cache().lock() {
        *g = Some((key, Instant::now(), view.clone()));
    }
    Ok(view)
}

fn cached_control(active: &str, task: &str) -> Option<serde_json::Value> {
    if let Ok(g) = round_cache().lock() {
        if let Some((k, _, v)) = g.as_ref() {
            if k.starts_with(&format!("{}:", active)) && (task.trim().is_empty() || v.task == task) {
                return Some(v.control.clone());
            }
        }
    }
    None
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

async fn submit_core(
    active: &str,
    task: &str,
    did: &str,
    self_note: &str,
    control: Option<serde_json::Value>,
    token: &CancelToken,
) -> Result<FeedbackView, String> {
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
    let next_idx = state::next_item(active).map(|(i, _)| i);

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
            let feedback = format!("离线本地判定（{}）：{}", v.verifier, v.reason);
            let verdict = format!(
                "{}（离线本地判定 {}）",
                if v.passed { "过" } else { "再练" },
                v.verifier
            );
            if let Some(idx) = next_idx {
                state::mark_item(active, idx, v.passed);
            }
            let attr = offline_attribution();
            state::append_round_with_context(
                active,
                task,
                did,
                &feedback,
                &verdict,
                &v.verifier,
                &hints_state,
                Some(&attr),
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
                    .verifier(&v.verifier),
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
                },
                &attr,
            ));
        }
        let p = provider.expect("online implies provider");
        match llm::judge_cancellable(
            &log.goal,
            task,
            did,
            &log.recent.join("\n"),
            &p,
            Some(&hint),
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
                let verdict = format!(
                    "{}（本地判定 {}）",
                    if passed { "过" } else { "再练" },
                    v.verifier
                );
                if let Some(idx) = next_idx {
                    state::mark_item(active, idx, passed);
                }
                state::append_round_with_context(
                    active,
                    task,
                    did,
                    &feedback,
                    &verdict,
                    &v.verifier,
                    &hints_state,
                    Some(&attr),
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
                    },
                    &attr,
                ))
            }
            Err(e) => {
                if e.is_cancelled() {
                    return Err("已取消".into());
                }
                mark_coach_submitted_attempt(active, task);
                Ok(judge_failed(e.summary(), e.summary(), &v.verifier))
            }
        }
    } else {
        // 2) 文本题 / 无答案键：LLM 判定
        if offline {
            let started = Instant::now();
            let feedback = if self_note.trim().is_empty() {
                "离线模式：点评未生成，已保留你的作答（离线自评，未计入进度）".into()
            } else {
                format!("离线自评（未调用模型）：{}", self_note.trim())
            };
            let verdict = "离线自评（未计入进度）".to_string();
            let attr = offline_attribution();
            state::append_round_with_context(
                active,
                task,
                did,
                &feedback,
                &verdict,
                "offline-self",
                &hints_state,
                Some(&attr),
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
                    .verifier("offline-self"),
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
                },
                &attr,
            ));
        }
        let p = provider.expect("online implies provider");
        match llm::judge_cancellable(
            &log.goal,
            task,
            did,
            &log.recent.join("\n"),
            &p,
            None,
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
                let feedback = jr.judge.feedback;
                let verdict = format!("{}（模型判定）", if passed { "过" } else { "再练" });
                if let Some(idx) = next_idx {
                    state::mark_item(active, idx, passed);
                }
                state::append_round_with_context(
                    active,
                    task,
                    did,
                    &feedback,
                    &verdict,
                    "llm-v1",
                    &hints_state,
                    Some(&attr),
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
                    },
                    &attr,
                ))
            }
            Err(e) => {
                if e.is_cancelled() {
                    return Err("已取消".into());
                }
                mark_coach_submitted_attempt(active, task);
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
) -> Result<FeedbackView, String> {
    emit_phase(&app, "判定");
    let active = state::current_direction();
    let token = begin_request("submit_round");
    let res = submit_core(&active, &task, &did, &self_note, control, &token).await;
    end_request(&token);
    emit_phase(&app, "");
    res
}

/// 作答前逐级提示：最多 2 级/题，按 1 → 2 逐级请求；提交后硬拒绝；离线/失败给明确标注的离线提示。
#[tauri::command(rename_all = "snake_case")]
pub async fn request_hint(
    app: tauri::AppHandle,
    level: u32,
    task: String,
    control: Option<serde_json::Value>,
) -> Result<HintView, String> {
    emit_phase(&app, "提示");
    let active = state::current_direction();
    if active.is_empty() {
        emit_phase(&app, "");
        return Err("还没有方向".into());
    }
    let log = state::parse_log(&active);
    let (_idx, item) = match state::next_item(&active) {
        Some(v) => v,
        None => {
            emit_phase(&app, "");
            return Err("当前没有可提示的题目".into());
        }
    };
    let (delivered, submitted, stored_task) = match coach_hint_snapshot(&active, &task) {
        Ok(v) => v,
        Err(e) => {
            emit_phase(&app, "");
            return Err(e);
        }
    };
    if let Err(e) = coach::validate_hint_request(level, &delivered, submitted) {
        emit_phase(&app, "");
        return Err(e);
    }
    let task_use = if task.trim().is_empty() {
        if stored_task.trim().is_empty() { item } else { stored_task }
    } else {
        task.trim().to_string()
    };
    let control = control
        .or_else(|| cached_control(&active, &task_use))
        .unwrap_or_else(|| serde_json::json!({"type": "text"}));
    let s = state::settings();
    let p = effective_provider(&s);
    let token = begin_request("hint");
    let res = coach::generate_hint(&log.goal, &task_use, level, &control, &p, &token).await;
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
    if let Some(v) = api_key {
        if !v.trim().is_empty() {
            p.api_key = v.trim().to_string();
        }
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
        Err(e) => e.to_string(),
    };
    let quality_message = match &quality_res {
        Ok((ms, reply)) => format!("已连通 · {}ms{}", ms, if reply.is_empty() { String::new() } else { format!(" · {}", reply) }),
        Err(e) => e.to_string(),
    };
    let trace_ping = |stage: &str, model: &str, res: &Result<(u64, String), llm::LlmError>, dur: u64| {
        let (result, error) = match res {
            Ok(_) => ("ok", String::new()),
            Err(e) if e.is_cancelled() => ("cancelled", e.summary()),
            Err(e) => ("error", e.summary()),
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
    reset_coach();
    state_view()
}

/// 「新方向」是一个明确的视图意图（进门），不是"清掉 active 再碰运气让 get_round 报错"。
#[tauri::command(rename_all = "snake_case")]
pub fn new_direction(app: tauri::AppHandle) -> StateView {
    cancel_inflight();
    state::set_current("");
    clear_round_cache();
    reset_coach();
    emit_view(&app, "entry");
    if let Some(w) = window(&app, "board") {
        place_board(&app);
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
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub fn export_data(path: Option<String>) -> Result<ExportView, String> {
    let entries = state::export_entries()?;
    let count = entries
        .iter()
        .filter(|(n, _)| n.starts_with("logs/") && !n.starts_with("logs/reviews/"))
        .count();
    let bytes = crate::zipmini::write_zip(&entries)?;
    let target = path
        .filter(|x| !x.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| state::root_dir().join("forge-export.zip"));
    state::atomic_write(&target, &bytes).map_err(|e| format!("写导出包失败：{}", e))?;
    Ok(ExportView {
        ok: true,
        path: target.to_string_lossy().to_string(),
        message: format!("已导出 {} 个方向（不含密钥）", count),
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn import_data(path: Option<String>) -> Result<StateView, String> {
    let source = path
        .filter(|x| !x.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| state::root_dir().join("forge-export.zip"));
    let bytes = std::fs::read(&source).map_err(|e| format!("读不到导出包：{}", e))?;
    let entries = crate::zipmini::read_zip(&bytes)?;
    state::import_entries(&entries)?;
    clear_round_cache();
    reset_coach();
    Ok(state_view())
}

// ---------------------------------------------------------------- 窗口几何 / 状态

fn window(app: &tauri::AppHandle, label: &str) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(label)
}

fn is_visible(w: &tauri::WebviewWindow) -> bool {
    w.is_visible().unwrap_or(false)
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
        emit_view(&app, "round");
        place_board(&app);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        if is_visible(&w) {
            let _ = w.hide();
            return;
        }
        open_board(app);
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        let _ = w.hide();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_providers(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        emit_view(&app, "providers");
        place_board(&app);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_log_view(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        emit_view(&app, "log");
        place_board(&app);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_pet_menu(app: tauri::AppHandle) {
    let (w, h) = menu_size(&app, "petMenu", 272, 190);
    place_menu(&app, "petMenu", true, w, h);
    if let Some(w) = window(&app, "petMenu") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn hide_pet_menu(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "petMenu") {
        let _ = w.hide();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn show_sys_menu(app: tauri::AppHandle) {
    let (w, h) = menu_size(&app, "sysMenu", 272, 340);
    place_menu(&app, "sysMenu", false, w, h);
    if let Some(w) = window(&app, "sysMenu") {
        let _ = w.show();
        let _ = w.set_focus();
    }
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
        let lw = w.max(420.0).min(1000.0);
        let lh = h.max(200.0).min(820.0);
        let scale = win.scale_factor().unwrap_or(1.0);
        let (pw, ph) = ((lw * scale) as i32, (lh * scale) as i32);
        if let Ok(cur) = win.inner_size() {
            if (cur.width as i32 - pw).abs() < 2 && (cur.height as i32 - ph).abs() < 4 {
                return;
            }
        }
        let _ = win.set_size(tauri::LogicalSize::new(lw, lh));
        anchor_board(&app, pw, ph);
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
        let (delivered, submitted, stored) = coach_hint_snapshot("围棋", "数气").unwrap();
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
        let (_, used, remaining, submitted) = coach_hint_view("围棋", "数气");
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
        let (after_hints, after_submitted, _) = coach_hint_snapshot("围棋", "数气").unwrap();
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
        state::clear_provider_key(&id).unwrap();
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
}
