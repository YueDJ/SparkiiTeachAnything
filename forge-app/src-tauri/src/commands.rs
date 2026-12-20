use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

use crate::{llm, state};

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

#[derive(Serialize)]
pub struct StateView {
    pub has_direction: bool,
    pub active: String,
    pub goal: String,
    pub directions: Vec<state::Direction>,
    pub items: Vec<state::MapItem>,
    pub recent: Vec<String>,
    pub done: u32,
    pub total: u32,
    pub last_note: String,
    pub has_key: bool,
}

#[derive(Serialize)]
pub struct ClarifyView {
    pub goal: String,
    pub reply: String,
    pub sections: Vec<String>,
    pub map: Vec<String>,
    pub suggested_name: String,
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
}

#[derive(Serialize)]
pub struct FeedbackView {
    pub feedback: String,
    pub passed: bool,
    pub left: u32,
    pub done: u32,
    pub total: u32,
    pub items: Vec<state::MapItem>,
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
}

#[derive(Serialize)]
pub struct PingView {
    pub ok: bool,
    pub message: String,
    pub ms: u64,
}

fn provider_of(base: &str) -> String {
    if base.contains("deepseek") {
        "DeepSeek".into()
    } else if base.contains("openai.com") {
        "OpenAI".into()
    } else if base.contains("127.0.0.1") || base.contains("localhost") {
        "本地".into()
    } else {
        "自定义".into()
    }
}

fn counts(items: &[state::MapItem]) -> (u32, u32) {
    (
        items.iter().filter(|i| i.state == "x").count() as u32,
        items.len() as u32,
    )
}

fn state_view() -> StateView {
    let active = state::current_direction();
    let directions = state::list_directions();
    let has_key = llm::enabled();
    if active.is_empty() {
        return StateView {
            has_direction: false,
            active: String::new(),
            goal: String::new(),
            directions,
            items: Vec::new(),
            recent: Vec::new(),
            done: 0,
            total: 0,
            last_note: String::new(),
            has_key,
        };
    }
    let log = state::parse_log(&active);
    let (done, total) = counts(&log.items);
    StateView {
        has_direction: true,
        active,
        goal: log.goal,
        directions,
        items: log.items,
        recent: log.recent,
        done,
        total,
        last_note: log.last_note,
        has_key,
    }
}

fn system_view() -> SystemView {
    let s = state::settings();
    let u = state::usage();
    SystemView {
        directions: state::list_directions(),
        active: s.active.clone(),
        total_tokens: u.total_tokens,
        calls: u.calls,
        month_tokens: u.month_tokens,
        month: u.month,
        model: s.model.clone(),
        base_url: s.base_url.clone(),
        has_key: !s.api_key.is_empty(),
        logs_path: state::logs_dir().to_string_lossy().to_string(),
        pet_hidden: PET_HIDDEN.load(Ordering::Relaxed),
        quality_model: s.quality_model.clone(),
        quality_model_hint: state::QUALITY_MODEL_HINT.to_string(),
        provider: provider_of(&s.base_url),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn get_state() -> StateView {
    state_view()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clarify(app: tauri::AppHandle, text: String) -> Result<ClarifyView, String> {
    emit_phase(&app, "译文");
    let s = state::settings();
    let (c, tokens) = llm::clarify(&text, &s).await?;
    if tokens > 0 {
        state::add_usage(tokens);
    }
    emit_phase(&app, "");
    Ok(ClarifyView {
        suggested_name: c.suggested_name,
        goal: c.goal,
        reply: c.reply,
        sections: c.sections,
        map: c.map,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_direction(name: String, goal: String, map: Vec<String>) -> Result<StateView, String> {
    if name.trim().is_empty() {
        return Err("方向名不能为空".into());
    }
    state::ensure_direction(&name, &goal, &map)?;
    state::set_current(&name);
    Ok(state_view())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_round(app: tauri::AppHandle) -> Result<RoundView, String> {
    emit_phase(&app, "板书 · 题");
    let r = get_round_impl().await;
    emit_phase(&app, "");
    r
}

async fn get_round_impl() -> Result<RoundView, String> {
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
    };
    let (idx, item) = match state::next_item(&active) {
        Some(v) => v,
        None => return Ok(empty),
    };
    let key = format!("{}:{}", active, idx);
    if let Ok(g) = round_cache().lock() {
        if let Some((k, t, v)) = g.as_ref() {
            if *k == key && t.elapsed() < ROUND_TTL {
                state::trace("round.cache", true, 0, "命中本轮缓存，未重复调用模型");
                return Ok(v.clone());
            }
        }
    }
    let s = state::settings();
    let (spec, tokens) = llm::make_round(&log.goal, &item, &log.recent.join("\n"), &s).await?;
    if tokens > 0 {
        state::add_usage(tokens);
    }
    let view = RoundView {
        active,
        goal: log.goal,
        look_html: spec.look_html,
        task: spec.task,
        control: spec.control,
        items: log.items,
        done,
        total,
        recent: log.recent,
        no_more: false,
    };
    if let Ok(mut g) = round_cache().lock() {
        *g = Some((key, Instant::now(), view.clone()));
    }
    Ok(view)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_round(
    app: tauri::AppHandle,
    task: String,
    did: String,
    self_note: String,
) -> Result<FeedbackView, String> {
    emit_phase(&app, "点评");
    let active = state::current_direction();
    if active.is_empty() || did.trim().is_empty() {
        emit_phase(&app, "");
        return Err("还没提交尝试".into());
    }
    let log = state::parse_log(&active);
    let s = state::settings();
    let (judge, tokens) = llm::judge(&log.goal, &task, &did, &log.recent.join("\n"), &s).await?;
    let feedback = if judge.feedback.trim().is_empty() {
        if self_note.trim().is_empty() {
            "（这次没写点评）".into()
        } else {
            self_note
        }
    } else {
        judge.feedback
    };
    if let Some((idx, _)) = state::next_item(&active) {
        state::mark_item(&active, idx, judge.passed);
    }
    state::append_round(&active, &task, &did, &feedback)?;
    clear_round_cache(); // 地图项已前进，下一轮必须重新生成
    if tokens > 0 {
        state::add_usage(tokens);
    }
    let after = state::parse_log(&active);
    let (done, total) = counts(&after.items);
    emit_phase(&app, "");
    Ok(FeedbackView {
        feedback,
        passed: judge.passed,
        left: total - done,
        done,
        total,
        items: after.items,
    })
}

/// 配置界面里的「测试」：允许先用表单里尚未保存的值试连，不落盘。
#[tauri::command(rename_all = "snake_case")]
pub async fn test_connection(
    api_key: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
) -> PingView {
    let mut s = state::settings();
    if let Some(v) = api_key {
        if !v.trim().is_empty() {
            s.api_key = v.trim().to_string();
        }
    }
    if let Some(v) = base_url {
        if !v.trim().is_empty() {
            s.base_url = v.trim().trim_end_matches('/').to_string();
        }
    }
    if let Some(v) = model {
        if !v.trim().is_empty() {
            s.model = v.trim().to_string();
        }
    }
    match llm::ping(&s).await {
        Ok((ms, reply)) => {
            state::trace("ping", true, 0, &format!("{} · {} · {}ms", provider_of(&s.base_url), s.model, ms));
            PingView {
                ok: true,
                message: if reply.is_empty() {
                    format!("已连通 · {}ms", ms)
                } else {
                    format!("已连通 · {}ms · {}", ms, reply)
                },
                ms,
            }
        }
        Err(e) => {
            state::trace("ping", false, 0, &format!("自检失败：{}", e));
            PingView { ok: false, message: e, ms: 0 }
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn switch_direction(name: String) -> StateView {
    state::set_current(&name);
    state_view()
}

/// 「新方向」是一个明确的视图意图（进门），不是"清掉 active 再碰运气让 get_round 报错"。
/// 清空当前方向、发 entry 意图、直接把画布带到进门视图。
#[tauri::command(rename_all = "snake_case")]
pub fn new_direction(app: tauri::AppHandle) -> StateView {
    state::set_current("");
    clear_round_cache();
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
    let mut s = state::settings();
    if !api_key.trim().is_empty() {
        s.api_key = api_key.trim().to_string();
    }
    if !base_url.trim().is_empty() {
        s.base_url = base_url.trim_end_matches('/').to_string();
    }
    if !model.trim().is_empty() {
        s.model = model.trim().to_string();
    }
    if !quality_model.trim().is_empty() {
        s.quality_model = quality_model.trim().to_string();
    }
    let _ = state::save_settings(&s);
    system_view()
}

fn window(app: &tauri::AppHandle, label: &str) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(label)
}

fn is_visible(w: &tauri::WebviewWindow) -> bool {
    w.is_visible().unwrap_or(false)
}

fn emit_view(app: &tauri::AppHandle, v: &str) {
    let _ = app.emit("forge-view", v.to_string());
}

/// 让画布知道后台正在算哪一段，而不是对着一个不动的小框发呆。
fn emit_phase(app: &tauri::AppHandle, p: &str) {
    let _ = app.emit("forge-phase", p.to_string());
}

/// 纯几何：给定桌宠圆点中心、屏幕物理矩形、黑板物理尺寸，算 (x, y, w, h)。
/// 右边缘落在圆点右侧 24px，底边落在圆点上方 12px；尺寸与位置都夹在屏幕内。
fn board_geometry(dot: (i32, i32), screen: (i32, i32, i32, i32), w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (left, top, right, bottom) = screen;
    let w = w.clamp(420, (right - left) - 24);
    let h = h.clamp(200, (bottom - top) - 24);
    let x = (dot.0 + 24 - w).clamp(left + 12, right - 12 - w);
    let y = (dot.1 - 12 - h).clamp(top + 12, bottom - 12 - h);
    (x, y, w, h)
}

/// 黑板贴桌宠圆点：桌宠被拖动、内容变高变宽后每次显示/缩放都会重算。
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

/// 读窗口当前物理尺寸再锚定：显示前 / 尺寸变化后都调一次。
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

/// 用窗口的实际尺寸定位：配置区展开过之后菜单会变高，硬编码 340 会把窗口推到屏幕外。
fn menu_size(app: &tauri::AppHandle, label: &str, dw: i32, dh: i32) -> (i32, i32) {
    window(app, label)
        .and_then(|w| w.inner_size().ok())
        .map(|s| (s.width as i32, s.height as i32))
        .unwrap_or((dw, dh))
}

/// 菜单贴自己的锚点：桌宠菜单贴圆点，系统菜单贴托盘区（屏幕右下、任务栏之上）。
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
    // 顶部那一行不能被推到屏幕外：两个方向都夹到可完整显示的范围内。
    let max_x = (right - 8 - w).max(left + 8);
    let max_y = (bottom - 56 - h).max(top + 8);
    x = x.clamp(left + 8, max_x);
    y = y.clamp(top + 8, max_y);
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

/// 菜单/托盘主动唤起时用这个：只打开，不 toggle。
#[tauri::command(rename_all = "snake_case")]
pub fn open_board(app: tauri::AppHandle) {
    if let Some(w) = window(&app, "board") {
        emit_view(&app, "round");
        place_board(&app);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 桌宠左键：开↔关的 toggle。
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
    let _ = std::process::Command::new("explorer").arg(p).spawn();
}

/// 菜单内容变化（如展开配置编辑区）后按内容高度调窗口，并重新贴锚点。
#[tauri::command(rename_all = "snake_case")]
pub fn resize_menu(app: tauri::AppHandle, label: String, w: f64, h: f64) {
    let w = w.clamp(240.0, 360.0);
    let h = h.clamp(160.0, 620.0);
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
        // 尺寸没变就什么都不做：避免 set_size -> DWM 事件 -> ResizeObserver -> fit 的反馈环。
        if let Ok(cur) = win.inner_size() {
            if (cur.width as i32 - pw).abs() < 2 && (cur.height as i32 - ph).abs() < 2 {
                return;
            }
        }
        let _ = win.set_size(tauri::LogicalSize::new(lw, lh));
        // 内容变高/变宽后，右上角展开的锚点必须跟着重算，否则窗口会往左上漂。
        anchor_board(&app, pw, ph);
    }
}

/// 前端 invoke 失败时把真实原因写进 trace，别再用「没接上」这种黑话盖住问题。
#[tauri::command(rename_all = "snake_case")]
pub fn ui_error(stage: String, message: String) {
    state::trace("ui.error", false, 0, &format!("{} · {}", stage, short_note(&message)));
}

fn short_note(s: &str) -> String {
    s.chars().take(180).collect::<String>().replace('\n', " / ")
}

#[tauri::command(rename_all = "snake_case")]
pub fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::board_geometry;

    const SCREEN: (i32, i32, i32, i32) = (0, 0, 1920, 1080);
    // 实测：pet 窗口 (1686,856,140x140) -> 圆点中心 (1756,926)
    const DOT: (i32, i32) = (1756, 926);

    /// 直接问宏展开后的参数键：这比读源码字符串更能证明契约真的生效。
    #[test]
    fn ipc_command_metadata_keys_are_snake_case() {
        let sub = tauri::command_metadata!(submit_round);
        assert!(sub.arguments.contains(&"self_note"), "实际参数键: {:?}", sub.arguments);
        let set = tauri::command_metadata!(set_settings);
        for k in ["api_key", "base_url", "model", "quality_model"] {
            assert!(set.arguments.contains(&k), "{} 缺失，实际: {:?}", k, set.arguments);
        }
        assert!(!set.arguments.contains(&"apiKey"));
    }

    /// Tauri 2 默认把命令参数当 camelCase 读；前端/mock 一直用 snake_case。
    /// 契约必须显式钉死在 rename_all，两边都别再猜。
    #[test]
    fn ipc_contract_is_snake_case_on_both_sides() {
        let src = std::fs::read_to_string("src/commands.rs").unwrap();
        assert!(
            src.matches("rename_all = \"snake_case\"").count() >= 20,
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
}
