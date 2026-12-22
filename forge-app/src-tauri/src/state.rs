//! Sparky Learn Anything 的本地状态：可读可改的 md 日志 + 小的 json 配置。
//! 所有文件 IO 都优雅降级，绝不 panic；写入走临时文件 + 原子 rename，并保留 .bak。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

const MARK: &str = "## 地图（草稿，随时改）";
const RECENT_LIMIT: usize = 8;
pub const SETTINGS_VERSION: u32 = 2;
pub const TRACE_MAX_BYTES: u64 = 512 * 1024;

// DeepSeek 官方 OpenAI 兼容端点 / 模型（api-docs.deepseek.com）：
// base_url=https://api.deepseek.com；主模型与质量模型默认均为 deepseek-flash。
pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-flash";
pub const QUALITY_MODEL_HINT: &str = "deepseek-flash";

static ROOT: OnceLock<RwLock<PathBuf>> = OnceLock::new();
static WRITE_LOCK: Mutex<()> = Mutex::new(());
static ID_SEQ: AtomicU64 = AtomicU64::new(1);

fn root_slot() -> &'static RwLock<PathBuf> {
    ROOT.get_or_init(|| {
        RwLock::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    })
}

fn root() -> PathBuf {
    root_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn root_dir() -> PathBuf {
    root()
}

fn month_now() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

fn env_or(name: &str, default: &str) -> String {
    match std::env::var(name) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => default.to_string(),
    }
}

// ---------------------------------------------------------------- 原子写与恢复

fn signed_path(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

fn backup_path(path: &Path) -> PathBuf {
    signed_path(path, ".bak")
}

fn tmp_path(path: &Path, tag: &str) -> PathBuf {
    signed_path(path, &format!(".{}.tmp", tag))
}

fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(first) => {
            // Windows 上目标存在时偶发共享冲突：退一步删旧再改名。
            if to.exists() {
                let _ = std::fs::remove_file(to);
                if std::fs::rename(from, to).is_ok() {
                    return Ok(());
                }
            }
            Err(first)
        }
    }
}

fn write_file_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    let _ = f.sync_all();
    Ok(())
}

/// 原子写：先写 .tmp，同步，再把旧版本存为 .bak，最后 rename 覆盖。
/// 任何一步失败都不会把主文件截断；旧版本保留在 .bak。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(path, "write");
    write_file_synced(&tmp, bytes)?;
    if path.exists() {
        if let Ok(old) = std::fs::read(path) {
            let bak_tmp = tmp_path(path, "bak");
            if write_file_synced(&bak_tmp, &old).is_ok() {
                let bak = backup_path(path);
                let _ = rename_replace(&bak_tmp, &bak);
            }
        }
    }
    rename_replace(&tmp, path)
}

/// 从 .bak 恢复主文件时只写主文件，不能把损坏的主文件再覆盖回 .bak。
fn restore_primary_no_backup(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tmp_path(path, "restore");
    write_file_synced(&tmp, bytes)?;
    rename_replace(&tmp, path)
}

/// 读文件；主文件缺失/损坏时回退 .bak，并用 .bak 恢复主文件。
pub fn read_text_recover(path: &Path, validate: impl Fn(&str) -> bool) -> Option<String> {
    if let Ok(t) = std::fs::read_to_string(path) {
        if validate(&t) {
            return Some(t);
        }
    }
    let bak = backup_path(path);
    if let Ok(t) = std::fs::read_to_string(&bak) {
        if validate(&t) {
            let _ = restore_primary_no_backup(path, t.as_bytes());
            return Some(t);
        }
    }
    None
}

fn valid_json_text(t: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(t)
        .map(|v| v.is_object())
        .unwrap_or(false)
}

fn read_json_value(path: &Path) -> Option<serde_json::Value> {
    let text = read_text_recover(path, valid_json_text)?;
    serde_json::from_str(&text).ok()
}

fn looks_like_log(t: &str) -> bool {
    !t.trim().is_empty()
        && (t.contains("## 地图") || t.contains("目标：") || t.contains("# forge - "))
}

// ---------------------------------------------------------------- 方向 / 日志基础

/// 方向名即文件名，过滤 Windows 非法字符并做长度/设备名保护。
fn safe_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .filter(|&c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(60)
        .collect();
    let s = s.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    let upper = s.to_ascii_uppercase();
    const RESERVED: [&str; 8] = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "LPT1", "LPT2"];
    if RESERVED.contains(&upper.as_str()) {
        return format!("_{}", s);
    }
    s
}

pub fn sanitize_direction_name(name: &str) -> String {
    safe_name(name)
}

fn log_path(name: &str) -> Option<PathBuf> {
    let safe = safe_name(name);
    if safe.is_empty() {
        None
    } else {
        Some(logs_dir().join(format!("{}.md", safe)))
    }
}

/// 把多行文本压成一行，避免破坏 md 的逐行结构。
fn one_line(s: &str, sep: &str) -> String {
    s.replace('\r', " ").replace('\n', sep).trim().to_string()
}

fn clean_task(t: &str) -> String {
    let mut s = t.trim().to_string();
    if let Some(rest) = s.strip_prefix("- [") {
        if let Some(p) = rest.find("] ") {
            s = rest[p + 2..].trim().to_string();
        }
    }
    for p in ["- ", "• ", "* ", "> "] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.trim().to_string();
            break;
        }
    }
    // 去掉 "1. " / "1、" 之类的编号前缀
    let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < s.len() {
        let tail = &s[digits..];
        if let Some(r) = tail.strip_prefix(". ").or_else(|| tail.strip_prefix("、")) {
            s = r.trim().to_string();
        }
    }
    s.replace('\r', " ").replace('\n', " ").trim().to_string()
}

fn parse_item(line: &str) -> Option<MapItem> {
    let line = line.trim_end_matches('\r');
    let rest = line.strip_prefix("- [")?;
    let mut cs = rest.chars();
    let st = cs.next()?;
    let tail = cs.as_str();
    let text = tail.strip_prefix("] ")?;
    let state = match st {
        'x' => "x",
        '·' => "·",
        's' => "s",
        _ => " ",
    };
    Some(MapItem {
        text: text.trim().to_string(),
        state: state.to_string(),
    })
}

/// 地图段落的行区间；没有地图标题时，全文都算候选。
fn map_bounds(lines: &[&str]) -> (usize, usize) {
    if let Some(i) = lines.iter().position(|l| l.trim_start().starts_with("## 地图")) {
        let start = i + 1;
        let end = (start..lines.len())
            .find(|&j| lines[j].trim_start().starts_with("## "))
            .unwrap_or(lines.len());
        (start, end)
    } else {
        (0, lines.len())
    }
}

/// 解析应用数据目录：默认 `%APPDATA%\com.forge.desktop\forge`；
/// 可用 `FORGE_DATA_DIR` / `SPARKY_DATA_DIR` 覆盖到隔离目录（QA 实机验证与自动化用），
/// 避免测试或验收读写真实用户数据。两者同时设置时 FORGE_DATA_DIR 优先。
pub fn resolve_data_dir(app_config_dir: std::path::PathBuf) -> std::path::PathBuf {
    for name in ["FORGE_DATA_DIR", "SPARKY_DATA_DIR"] {
        if let Ok(v) = std::env::var(name) {
            let t = v.trim();
            if !t.is_empty() {
                return std::path::PathBuf::from(t);
            }
        }
    }
    app_config_dir.join("forge")
}

pub fn init(dir: std::path::PathBuf) {
    {
        let slot = root_slot();
        let mut g = slot.write().unwrap_or_else(|e| e.into_inner());
        *g = dir.clone();
    }
    let _ = std::fs::create_dir_all(dir.join("logs"));
    // 触发一次加载：自动迁移旧单配置 settings.json 并回退 .bak。
    let _ = settings();
}

#[cfg(test)]
pub(crate) fn set_root_for_test(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-test-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    init(d.clone());
    d
}

#[cfg(test)]
pub(crate) fn test_root(tag: &str) -> (std::sync::MutexGuard<'static, ()>, PathBuf) {
    // 用固定静态锁串行化所有会改 root() 的单测。
    static TEST_ROOT_LOCK: Mutex<()> = Mutex::new(());
    let guard = TEST_ROOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = set_root_for_test(tag);
    (guard, d)
}

pub fn logs_dir() -> std::path::PathBuf {
    root().join("logs")
}

/// D3 阶段复盘报告目录：独立于每轮 md 日志，导出/导入时随 logs/ 一起打包。
pub fn reports_dir() -> std::path::PathBuf {
    logs_dir().join("reviews")
}

/// 方向级阶段复盘报告路径：`logs/reviews/<方向>.md`（不会出现在方向列表里，也不改每轮日志）。
pub fn report_path(name: &str) -> Option<PathBuf> {
    let safe = safe_name(name);
    if safe.is_empty() {
        None
    } else {
        Some(reports_dir().join(format!("{}.md", safe)))
    }
}

// ---------------------------------------------------------------- Agent mode artifacts (Phase I)

/// Agent 模式方向目录：`logs/agent/<方向>/`（plan 版本、session、pending step、attempts、metrics）。
/// 旧方向没有该目录即走 legacy 流程；导出/导入随 logs/agent 一并打包（不含任何密钥）。
pub fn agent_dir(name: &str) -> Option<PathBuf> {
    let safe = safe_name(name);
    if safe.is_empty() {
        None
    } else {
        Some(logs_dir().join("agent").join(safe))
    }
}

pub fn clear_agent(name: &str) {
    if let Some(dir) = agent_dir(name) {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn rename_agent_dir(old_name: &str, new_name: &str) {
    if let (Some(old), Some(new)) = (agent_dir(old_name), agent_dir(new_name)) {
        if old.exists() {
            if let Some(parent) = new.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if new.exists() {
                let _ = std::fs::remove_dir_all(&new);
            }
            let _ = std::fs::rename(&old, &new);
        }
    }
}

pub fn agent_safe_name(name: &str) -> String {
    safe_name(name)
}

// ---------------------------------------------------------------- 当前轮进度（pending，持久化）

/// D1 遗留修复：当前未完成题目的运行态（题目快照 + 已给提示 + 提交/判后/复盘状态）。
/// 独立存于 `logs/pending/<方向>.json`，不污染每轮 md 块，随导出/导入一起打包。
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default, PartialEq)]
pub struct PendingHint {
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub leak_filtered: bool,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub error: String,
}

/// 提交后供重启恢复的点评视图快照（不替代 md 真相）。
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default, PartialEq)]
pub struct PendingFeedback {
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub passed: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub verifier: String,
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub judge_failed: bool,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub error_point: String,
    #[serde(default)]
    pub misconception: String,
    #[serde(default)]
    pub next_focus: String,
    /// D5：本轮点评使用的策略版本与简洁度分档（旧 pending 为空，读取时按地图项状态兼容）。
    #[serde(default)]
    pub policy_version: String,
    #[serde(default)]
    pub feedback_tier: String,
    #[serde(default)]
    pub did: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default, PartialEq)]
pub struct PendingJudged {
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub did: String,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub passed: bool,
    #[serde(default)]
    pub verifier: String,
    #[serde(default)]
    pub control: serde_json::Value,
    #[serde(default)]
    pub hint_count: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default, PartialEq)]
pub struct PendingReview {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default, PartialEq)]
pub struct PendingRound {
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub item_index: usize,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub look_html: String,
    #[serde(default)]
    pub control: serde_json::Value,
    /// Phase B：ArtboardDoc 权威快照（旧 pending 无此字段，读取时由 look_html/control 兼容转换）。
    #[serde(default)]
    pub doc: serde_json::Value,
    #[serde(default)]
    pub look_degraded: bool,
    #[serde(default)]
    pub task_degraded: bool,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub misconception_feed: String,
    #[serde(default)]
    pub round_kind: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub variant_note: String,
    #[serde(default)]
    pub variant_prompt: String,
    /// D5：本轮应用的地图项状态与脚手架策略（重启后仍保留缩减后的提示预算）。
    #[serde(default)]
    pub item_state: String,
    #[serde(default)]
    pub policy_version: String,
    #[serde(default)]
    pub hint_budget: u32,
    #[serde(default)]
    pub feedback_tier: String,
    #[serde(default)]
    pub hints: Vec<PendingHint>,
    #[serde(default)]
    pub submitted: bool,
    #[serde(default)]
    pub judged: Option<PendingJudged>,
    #[serde(default)]
    pub feedback: Option<PendingFeedback>,
    #[serde(default)]
    pub review: Option<PendingReview>,
    #[serde(default)]
    pub updated_at: String,
}

pub fn pending_dir() -> PathBuf {
    logs_dir().join("pending")
}

pub fn pending_path(name: &str) -> Option<PathBuf> {
    let safe = safe_name(name);
    if safe.is_empty() {
        None
    } else {
        Some(pending_dir().join(format!("{}.json", safe)))
    }
}

pub fn load_pending(name: &str) -> Option<PendingRound> {
    let path = pending_path(name)?;
    let text = read_text_recover(&path, valid_json_text)?;
    let pr: PendingRound = serde_json::from_str(&text).ok()?;
    if pr.task.trim().is_empty() && pr.look_html.trim().is_empty() && pr.doc.is_null() {
        return None;
    }
    Some(pr)
}

pub fn save_pending(pr: &PendingRound) -> Result<(), String> {
    let safe = safe_name(&pr.direction);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = pending_path(&safe).ok_or_else(|| "pending 路径无效".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建 pending 目录失败：{}", e))?;
    }
    let mut out = pr.clone();
    out.direction = safe;
    out.updated_at = chrono::Utc::now().to_rfc3339();
    let body = serde_json::to_string_pretty(&out).map_err(|e| format!("序列化 pending 失败：{}", e))?;
    atomic_write(&path, body.as_bytes()).map_err(|e| format!("写 pending 失败：{}", e))
}

pub fn clear_pending(name: &str) {
    let Some(path) = pending_path(name) else {
        return;
    };
    for p in [
        path.clone(),
        backup_path(&path),
        tmp_path(&path, "write"),
        tmp_path(&path, "bak"),
    ] {
        if p.exists() {
            let _ = std::fs::remove_file(&p);
        }
    }
}

pub fn clear_all_pending() {
    let dir = pending_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// D1 遗留修复：导出默认目标改为可编辑的 timestamped 文件名，优先用户下载目录。
pub fn default_export_path() -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dir = user_export_dir();
    let mut n = 0u32;
    loop {
        let name = if n == 0 {
            format!("sparky-export-{}.zip", stamp)
        } else {
            format!("sparky-export-{}-{}.zip", stamp, n)
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

pub fn default_export_filename() -> String {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    format!("sparky-export-{}.zip", stamp)
}

fn user_export_dir() -> PathBuf {
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let dl = PathBuf::from(home).join("Downloads");
        if dl.is_dir() {
            return dl;
        }
    }
    root()
}

/// 兼容旧导入默认路径（用户可在 UI 里改成任意 zip 路径）。
pub fn default_import_path() -> PathBuf {
    root().join("forge-export.zip")
}

/// 测试/导入兼容：旧路径下没有任何 zip 时，找 root 下最新的 zip 作为默认导入候选。
pub fn latest_export_path() -> PathBuf {
    let dir = root();
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("zip") {
                if let Ok(md) = e.metadata() {
                    if let Ok(t) = md.modified() {
                        if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                            best = Some((t, p));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p).unwrap_or_else(default_import_path)
}

// ---------------------------------------------------------------- Provider 配置

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub struct ProviderConfig {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub quality_model: String,
    #[serde(default)]
    pub api_key: String,
}

impl ProviderConfig {
    pub fn has_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
    /// 本地 OpenAI 兼容端点（Ollama 等）无需密钥也视为可用；远端端点仍必须有密钥。
    pub fn is_local(&self) -> bool {
        is_local_base_url(&self.base_url)
    }
    /// 有密钥，或是本地端点，即视为可用真实模型（失败再走正常错误/降级路径）。
    pub fn configured(&self) -> bool {
        self.has_key() || self.is_local()
    }
    pub fn kind(&self) -> String {
        provider_name(&self.base_url)
    }
    fn normalized(mut self) -> Self {
        self.id = self.id.trim().to_string();
        self.name = self.name.trim().to_string();
        self.base_url = self.base_url.trim().trim_end_matches('/').to_string();
        self.model = self.model.trim().to_string();
        self.quality_model = self.quality_model.trim().to_string();
        self.api_key = self.api_key.trim().to_string();
        if self.base_url.is_empty() {
            self.base_url = DEFAULT_BASE_URL.to_string();
        }
        if self.model.is_empty() {
            self.model = DEFAULT_MODEL.to_string();
        }
        if self.quality_model.is_empty() {
            self.quality_model = self.model.clone();
        }
        if self.name.is_empty() {
            self.name = provider_name(&self.base_url);
        }
        self
    }
}

pub fn is_local_base_url(base: &str) -> bool {
    let b = base.trim().to_ascii_lowercase();
    let rest = b
        .strip_prefix("http://")
        .or_else(|| b.strip_prefix("https://"))
        .unwrap_or(&b);
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(r) = authority.strip_prefix('[') {
        r.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1")
        || host.starts_with("127.")
}

pub fn provider_name(base: &str) -> String {
    let b = base.to_ascii_lowercase();
    if is_local_base_url(base) {
        "本地".into()
    } else if b.contains("deepseek") {
        "DeepSeek".into()
    } else if b.contains("openai.com") {
        "OpenAI".into()
    } else {
        "自定义".into()
    }
}

fn new_provider_id() -> String {
    let ms = chrono::Utc::now().timestamp_millis();
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("p-{}-{}", ms, seq)
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub active_provider_id: String,
    /// 当前学习方向（保留旧字段名 active，兼容旧前端/md 迁移）。
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub onboarding_done: bool,
}

impl Settings {
    pub fn active_provider(&self) -> Option<&ProviderConfig> {
        if !self.active_provider_id.is_empty() {
            if let Some(p) = self.providers.iter().find(|p| p.id == self.active_provider_id) {
                return Some(p);
            }
        }
        self.providers.first()
    }
    pub fn online(&self) -> bool {
        self.active_provider().map(|p| p.configured()).unwrap_or(false)
    }
}

fn default_settings() -> Settings {
    let env_key = env_or("FORGE_API_KEY", "");
    if env_key.is_empty() {
        return Settings {
            version: SETTINGS_VERSION,
            providers: Vec::new(),
            active_provider_id: String::new(),
            active: String::new(),
            onboarding_done: false,
        };
    }
    let model = env_or("FORGE_MODEL", DEFAULT_MODEL);
    let quality_model = env_or("FORGE_QUALITY_MODEL", &model);
    let base_url = env_or("FORGE_BASE_URL", DEFAULT_BASE_URL);
    let p = ProviderConfig {
        id: "env".into(),
        name: provider_name(&base_url),
        base_url,
        model,
        quality_model,
        api_key: env_key,
    }
    .normalized();
    Settings {
        version: SETTINGS_VERSION,
        providers: vec![p],
        active_provider_id: "env".into(),
        active: String::new(),
        onboarding_done: true,
    }
}

fn normalize_settings(mut s: Settings) -> Settings {
    s.version = SETTINGS_VERSION;
    s.providers = s
        .providers
        .into_iter()
        .enumerate()
        .map(|(i, mut p)| {
            if p.id.trim().is_empty() {
                p.id = format!("provider-{}", i + 1);
            }
            p.normalized()
        })
        .filter(|p| !p.id.is_empty())
        .collect();
    // id 去重
    let mut seen = std::collections::HashSet::new();
    for p in s.providers.iter_mut() {
        let base = p.id.clone();
        let mut n = 1;
        while !seen.insert(p.id.clone()) {
            n += 1;
            p.id = format!("{}-{}", base, n);
        }
    }
    if !s.providers.iter().any(|p| p.id == s.active_provider_id) {
        s.active_provider_id = s
            .providers
            .first()
            .map(|p| p.id.clone())
            .unwrap_or_default();
    }
    s.active = safe_name(&s.active);
    s
}

fn legacy_settings(v: &serde_json::Value) -> Settings {
    let key = v.get("api_key").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let mut base = v
        .get("base_url")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let mut model = v.get("model").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if base.is_empty() {
        base = env_or("FORGE_BASE_URL", DEFAULT_BASE_URL);
    }
    if model.is_empty() {
        model = env_or("FORGE_MODEL", DEFAULT_MODEL);
    }
    // 老版本把 OpenAI 的 gpt-4o-mini 写死成默认；没有密钥也没改过配置时迁到 DeepSeek。
    let legacy_openai =
        key.is_empty() && base == "https://api.openai.com/v1" && (model == "gpt-4o-mini" || model.is_empty());
    if legacy_openai {
        base = DEFAULT_BASE_URL.to_string();
        model = DEFAULT_MODEL.to_string();
    }
    let quality_model = match v.get("quality_model").and_then(|x| x.as_str()) {
        Some(x) if !x.trim().is_empty() => x.trim().to_string(),
        _ => env_or("FORGE_QUALITY_MODEL", &model),
    };
    let active = v
        .get("active")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let p = ProviderConfig {
        id: "default".into(),
        name: provider_name(&base),
        base_url: base,
        model,
        quality_model,
        api_key: key.clone(),
    }
    .normalized();
    Settings {
        version: SETTINGS_VERSION,
        providers: vec![p],
        active_provider_id: "default".into(),
        active,
        onboarding_done: !key.is_empty(),
    }
}

fn parse_settings_value(v: &serde_json::Value) -> (Settings, bool) {
    let has_new_schema = v.get("providers").and_then(|x| x.as_array()).is_some()
        && v.get("version").and_then(|x| x.as_u64()).unwrap_or(0) >= SETTINGS_VERSION as u64;
    if has_new_schema {
        let mut s: Settings = serde_json::from_value(v.clone()).unwrap_or_else(|_| default_settings());
        s = normalize_settings(s);
        // 旧版本 v2 但字段不全时也回写一次规范化结果
        let dirty = v.get("version").and_then(|x| x.as_u64()) != Some(SETTINGS_VERSION as u64);
        (s, dirty)
    } else if v.get("providers").and_then(|x| x.as_array()).is_some() {
        let s: Settings = serde_json::from_value(v.clone()).unwrap_or_else(|_| default_settings());
        (normalize_settings(s), true)
    } else {
        (legacy_settings(v), true)
    }
}

fn load_settings_inner() -> (Settings, bool) {
    let path = root().join("settings.json");
    if !path.exists() && !backup_path(&path).exists() {
        return (default_settings(), false);
    }
    match read_json_value(&path) {
        Some(v) => {
            let (s, migrate) = parse_settings_value(&v);
            // 如果是从 .bak 恢复出来的，主文件此时已被恢复；仍需判断 schema。
            (s, migrate)
        }
        None => {
            // 主文件损坏且无可用 .bak：尝试读原始值里的旧字段（若有），否则默认。
            let raw = std::fs::read_to_string(&path).ok();
            if let Some(text) = raw {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                    let (s, _) = parse_settings_value(&v);
                    return (s, true);
                }
            }
            (default_settings(), true)
        }
    }
}

pub fn settings() -> Settings {
    let (s, dirty) = load_settings_inner();
    if dirty {
        let _ = save_settings(&s);
    }
    s
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    let dir = root();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建配置目录失败：{}", e))?;
    let mut out = normalize_settings(s.clone());
    out.version = SETTINGS_VERSION;
    let body = serde_json::to_string_pretty(&out).map_err(|e| format!("序列化配置失败：{}", e))?;
    atomic_write(&dir.join("settings.json"), body.as_bytes())
        .map_err(|e| format!("写配置失败：{}", e))
}

/// 新增或更新一套 Provider 配置。api_key=None/空 表示保留原密钥（编辑时留空不改）；
/// clear_key=true 显式清空密钥。返回更新后的 Settings。
pub fn upsert_provider(
    id: Option<&str>,
    name: &str,
    base_url: &str,
    model: &str,
    quality_model: &str,
    api_key: Option<&str>,
    clear_key: bool,
    make_active: bool,
) -> Result<Settings, String> {
    let mut s = settings();
    let id_opt = id.map(|x| x.trim()).filter(|x| !x.is_empty());
    let existing_idx = id_opt.and_then(|want| s.providers.iter().position(|p| p.id == want));
    let base = {
        let b = base_url.trim().trim_end_matches('/');
        if b.is_empty() {
            DEFAULT_BASE_URL
        } else {
            b
        }
    };
    let provider = ProviderConfig {
        id: existing_idx
            .map(|i| s.providers[i].id.clone())
            .unwrap_or_else(new_provider_id),
        name: name.trim().to_string(),
        base_url: base.to_string(),
        model: model.trim().to_string(),
        quality_model: quality_model.trim().to_string(),
        api_key: String::new(),
    };
    let provider = provider.normalized();
    let api_key_value = if clear_key {
        String::new()
    } else if let Some(k) = api_key {
        if k.trim().is_empty() {
            existing_idx.map(|i| s.providers[i].api_key.clone()).unwrap_or_default()
        } else {
            k.trim().to_string()
        }
    } else {
        existing_idx.map(|i| s.providers[i].api_key.clone()).unwrap_or_default()
    };
    let mut provider = provider;
    provider.api_key = api_key_value;
    match existing_idx {
        Some(i) => s.providers[i] = provider.clone(),
        None => s.providers.push(provider.clone()),
    }
    if make_active || s.active_provider_id.is_empty() {
        s.active_provider_id = provider.id.clone();
    }
    s.onboarding_done = true;
    s = normalize_settings(s);
    save_settings(&s)?;
    Ok(s)
}

pub fn delete_provider(id: &str) -> Result<Settings, String> {
    let mut s = settings();
    let before = s.providers.len();
    s.providers.retain(|p| p.id != id);
    if before == s.providers.len() {
        // 幂等：没找到也返回当前状态
        return Ok(s);
    }
    if s.active_provider_id == id {
        s.active_provider_id = s.providers.first().map(|p| p.id.clone()).unwrap_or_default();
    }
    s = normalize_settings(s);
    save_settings(&s)?;
    Ok(s)
}

pub fn set_active_provider(id: &str) -> Result<Settings, String> {
    let mut s = settings();
    if !s.providers.iter().any(|p| p.id == id) {
        return Err("找不到这套 Provider 配置".into());
    }
    s.active_provider_id = id.to_string();
    s.onboarding_done = true;
    save_settings(&s)?;
    Ok(s)
}

pub fn clear_provider_key(id: &str) -> Result<Settings, String> {
    let mut s = settings();
    let p = s
        .providers
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| "找不到这套 Provider 配置".to_string())?;
    p.api_key.clear();
    save_settings(&s)?;
    Ok(s)
}

pub fn dismiss_onboarding() -> Result<Settings, String> {
    let mut s = settings();
    s.onboarding_done = true;
    save_settings(&s)?;
    Ok(s)
}

/// 兼容旧前端/旧设置的入口：更新当前（或默认第一条）配置的四个字段。
pub fn legacy_set_settings(
    api_key: &str,
    base_url: &str,
    model: &str,
    quality_model: &str,
) -> Result<Settings, String> {
    let s = settings();
    let active = s
        .active_provider()
        .cloned()
        .unwrap_or_else(|| ProviderConfig {
            id: String::new(),
            name: String::new(),
            base_url: DEFAULT_BASE_URL.into(),
            model: DEFAULT_MODEL.into(),
            quality_model: DEFAULT_MODEL.into(),
            api_key: String::new(),
        });
    let id = if active.id.is_empty() {
        None
    } else {
        Some(active.id.as_str())
    };
    let next_base = if base_url.trim().is_empty() {
        active.base_url.clone()
    } else {
        base_url.trim().to_string()
    };
    let next_model = if model.trim().is_empty() {
        active.model.clone()
    } else {
        model.trim().to_string()
    };
    let next_quality = if quality_model.trim().is_empty() {
        next_model.clone()
    } else {
        quality_model.trim().to_string()
    };
    // 旧行为：空 api_key 保留原值（清除密钥走 clear_provider_key）。
    upsert_provider(
        id,
        &active.name,
        &next_base,
        &next_model,
        &next_quality,
        Some(api_key),
        false,
        true,
    )
}

// ---------------------------------------------------------------- 追踪 trace

#[derive(Clone, serde::Serialize)]
pub struct TraceEvent {
    pub ts: String,
    pub stage: String,
    pub duration_ms: u64,
    pub tokens: u64,
    pub model: String,
    pub prompt_version: String,
    /// ok / degraded / cancelled / error
    pub result: String,
    pub error: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub verifier: String,
    /// 兼容旧 trace 读取者的字段
    pub ok: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl TraceEvent {
    pub fn new(stage: &str, result: &str, tokens: u64, error: &str) -> Self {
        TraceEvent {
            ts: chrono::Utc::now().to_rfc3339(),
            stage: stage.to_string(),
            duration_ms: 0,
            tokens,
            model: String::new(),
            prompt_version: String::new(),
            result: result.to_string(),
            error: one_line(error, " / "),
            verifier: String::new(),
            ok: result == "ok",
            note: String::new(),
        }
    }
    pub fn duration(mut self, ms: u64) -> Self {
        self.duration_ms = ms;
        self
    }
    pub fn model(mut self, m: &str) -> Self {
        self.model = m.to_string();
        self
    }
    pub fn prompt(mut self, v: &str) -> Self {
        self.prompt_version = v.to_string();
        self
    }
    pub fn verifier(mut self, v: &str) -> Self {
        self.verifier = v.to_string();
        self
    }
    pub fn note(mut self, n: &str) -> Self {
        self.note = one_line(n, " / ");
        self
    }
}

/// 追加一条 trace。超过上限时轮转：trace.jsonl -> .1 -> .2（最多保留 2 份历史）。
pub fn trace_record(ev: &TraceEvent, max_bytes: u64) {
    let line = match serde_json::to_string(ev) {
        Ok(s) => s,
        Err(_) => return,
    };
    let dir = root();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("trace.jsonl");
    if let Ok(md) = std::fs::metadata(&path) {
        if md.len() >= max_bytes {
            let p1 = dir.join("trace.jsonl.1");
            let p2 = dir.join("trace.jsonl.2");
            let _ = std::fs::remove_file(&p2);
            if p1.exists() {
                let _ = std::fs::rename(&p1, &p2);
            }
            let _ = std::fs::rename(&path, &p1);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{}", line);
    }
}

pub fn trace_event(ev: TraceEvent) {
    trace_record(&ev, TRACE_MAX_BYTES);
}

/// 旧调用点兼容：默认把 !ok 记为 degraded，并把 note 放进 error。
pub fn trace(stage: &str, ok: bool, tokens: u64, note: &str) {
    let result = if ok { "ok" } else { "degraded" };
    let ev = TraceEvent::new(stage, result, tokens, if ok { "" } else { note }).note(note);
    trace_event(ev);
}

pub fn trace_call(
    stage: &str,
    duration_ms: u64,
    tokens: u64,
    model: &str,
    prompt_version: &str,
    result: &str,
    error: &str,
) {
    let ev = TraceEvent::new(stage, result, tokens, error)
        .duration(duration_ms)
        .model(model)
        .prompt(prompt_version);
    trace_event(ev);
}

// ---------------------------------------------------------------- 用量

#[derive(Clone, serde::Serialize)]
pub struct Usage {
    pub total_tokens: u64,
    pub calls: u64,
    pub month: String,
    pub month_tokens: u64,
}

fn read_usage() -> Usage {
    let mut u = Usage {
        total_tokens: 0,
        calls: 0,
        month: month_now(),
        month_tokens: 0,
    };
    let Some(v) = read_json_value(&root().join("usage.json")) else {
        return u;
    };
    u.total_tokens = v.get("total_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    u.calls = v.get("calls").and_then(|x| x.as_u64()).unwrap_or(0);
    u.month = v
        .get("month")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    u.month_tokens = v.get("month_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
    if u.month.is_empty() {
        u.month = month_now();
    }
    u
}

/// 跨月时把本月计数清零，保持展示与记账一致。
pub fn usage() -> Usage {
    let mut u = read_usage();
    let m = month_now();
    if u.month != m {
        u.month = m;
        u.month_tokens = 0;
    }
    u
}

pub fn add_usage(tokens: u64) {
    let mut u = usage();
    u.total_tokens = u.total_tokens.saturating_add(tokens);
    u.calls = u.calls.saturating_add(1);
    u.month_tokens = u.month_tokens.saturating_add(tokens);
    if let Ok(body) = serde_json::to_string_pretty(&u) {
        let _ = atomic_write(&root().join("usage.json"), body.as_bytes());
    }
}

// ---------------------------------------------------------------- 日志解析

#[derive(Clone, Debug, serde::Serialize)]
pub struct MapItem {
    pub text: String,
    pub state: String,
}

#[derive(Clone, serde::Serialize)]
pub struct Direction {
    pub name: String,
    pub goal: String,
    pub done: u32,
    pub total: u32,
    pub last_note: String,
    pub active: bool,
}

/// 打开方向时显示的「上次卡点 + 当前进度」一句话（纯本地派生，不调用模型）。
#[derive(Clone, serde::Serialize, Debug, Default, PartialEq)]
pub struct DirectionContext {
    pub has_history: bool,
    pub summary: String,
    pub last_stall: String,
    pub progress: String,
    pub current_item: String,
    pub done: u32,
    pub total: u32,
    pub last_round_ts: String,
}

/// 一条已给过的提示（写入该轮 md 日志，旧日志没有这些行时为默认值）。
#[derive(Clone, serde::Serialize, Debug, PartialEq)]
pub struct RoundHint {
    pub level: u32,
    pub text: String,
    /// model / offline / filtered
    pub source: String,
}

/// 误解标签最大长度（归一化后）；短标签，便于聚合与带入下一轮提示。
pub const MAX_TAG_CHARS: usize = 24;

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

/// 误解标签归一化：去空白/引号/方括号/句末标点；空泛词（无/没有/none…）视为空；
/// 硬上限 MAX_TAG_CHARS。模型输出与手改标签都走这里，保证聚合键稳定。
pub fn normalize_tag(raw: &str) -> String {
    let t: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cleaned = t
        .trim()
        .trim_matches(|c: char| {
            matches!(c, '"' | '\'' | '`' | '“' | '”' | '「' | '」' | '【' | '】' | '[' | ']' | '《' | '》')
        })
        .trim_end_matches(|c: char| matches!(c, '。' | '；' | ';' | '，' | ',' | '.' | '！' | '!' | '？' | '?'))
        .trim()
        .to_string();
    // 去掉首尾方括号/引号（模型可能输出 [漏看气] 或 「漏看气」）。
    loop {
        let before = cleaned.clone();
        cleaned = cleaned
            .trim()
            .trim_matches(|c: char| {
                matches!(c, '"' | '\'' | '`' | '“' | '”' | '「' | '」' | '【' | '】' | '[' | ']' | '《' | '》')
            })
            .trim()
            .to_string();
        if cleaned == before {
            break;
        }
    }
    let lower = cleaned.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "" | "无" | "没有" | "无错因" | "无误解" | "none" | "n/a" | "na" | "null" | "-" | "—"
    ) {
        return String::new();
    }
    cap_chars(&cleaned, MAX_TAG_CHARS)
}

/// 一轮的结构化错因归因（写入 md 的可选行；缺失/旧格式为默认值）。
#[derive(Clone, serde::Serialize, Debug, Default, PartialEq)]
pub struct RoundAttribution {
    /// structured / unavailable / offline / ""
    pub status: String,
    pub error_point: String,
    pub misconception: String,
    pub next_focus: String,
}

#[derive(Clone, serde::Serialize, Debug, Default)]
pub struct RoundRecord {
    pub ts: String,
    pub task: String,
    pub did: String,
    pub feedback: String,
    pub verdict: String,
    pub verifier: String,
    /// 该轮使用了几级提示（0 = 未用提示，旧日志无此行也解析为 0）。
    pub hint_count: u32,
    pub hints: Vec<RoundHint>,
    /// 判后复盘（可选；旧日志无此行为空）。
    pub review: String,
    /// 结构化归因状态：structured / unavailable / offline / ""（旧日志无此行）。
    pub attribution: String,
    /// 具体错在哪一步/哪一处（可选；空则未提供）。
    pub error_point: String,
    /// 误解标签（归一化后；pass 且无误解时为空字符串，不进入错因本）。
    pub misconception: String,
    /// 具体下一步（可选）。
    pub next_focus: String,
    /// D4：该轮绑定的地图项下标（0-based；旧日志无此行时为 None）。
    pub item_index: Option<usize>,
    /// D4：该轮绑定的地图项文字快照（用于地图重画后校验索引是否仍有效）。
    pub item_text: String,
    /// D4：轮次类型：""（普通）/ retry-variant（再练 · 变式）/ consolidation-variant（巩固 · 变式）
    pub round_kind: String,
    /// D4：变式生成状态："" / model / retried / fallback
    pub variant: String,
    /// D4：变式题面提示词版本（如 task-v4）
    pub variant_prompt: String,
    /// D4：该轮作答控件/答案摘要（供下一轮变式 prompt 与本地去重使用）
    pub control_summary: String,
    /// D5：本轮使用的版本化脚手架策略（旧日志无此行为空）与提示上限。
    pub policy_version: String,
    pub hint_budget: u32,
    /// Phase I：Agent 模式步骤/单元元数据（可选行；旧日志无此行为空）。
    pub step_id: String,
    pub unit_id: String,
}

/// D4 巩固队列：首次通过后隔 2 轮安排巩固，再通过后隔 5 轮安排第二次巩固。
pub const CONSOLIDATION_GAPS: [usize; 2] = [2, 5];
pub const ROUND_KIND_NORMAL: &str = "";
pub const ROUND_KIND_RETRY: &str = "retry-variant";
pub const ROUND_KIND_CONSOLIDATION: &str = "consolidation-variant";
pub const VARIANT_MODEL: &str = "model";
pub const VARIANT_RETRIED: &str = "retried";
pub const VARIANT_FALLBACK: &str = "fallback";

/// D4：写入一轮时附加的可选地图项/变式元数据（旧日志无这些行仍可读）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoundMeta {
    pub item_index: Option<usize>,
    pub item_text: String,
    pub round_kind: String,
    pub variant: String,
    pub variant_prompt: String,
    pub control_summary: String,
    /// D5：版本化脚手架策略与提示上限（可选行；旧日志没有仍可解析）。
    pub policy_version: String,
    pub hint_budget: u32,
    /// Phase I：Agent 步骤/单元元数据（可选行；旧日志没有仍可解析）。
    pub step_id: String,
    pub unit_id: String,
}

/// D4：下一轮选题结果（普通 / 再练变式 / 巩固变式）。
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub index: usize,
    pub text: String,
    /// "" / retry-variant / consolidation-variant
    pub kind: String,
    /// normal / due-retry / due-consolidation / normal-retry
    pub reason: String,
    /// 第几次巩固（0 = 首次通过后的第一次巩固，1 = 第二次）
    pub consolidation_stage: usize,
}

fn coord_text(r: u64, c: u64) -> String {
    if c < 26 {
        format!("{}{}", (b'A' + c as u8) as char, r + 1)
    } else {
        format!("({},{})", r, c)
    }
}

/// D4：把作答控件压成一行可读摘要，写入 md 的 `- 控件：` 行，
/// 供下一轮变式 prompt（上一次答案/控件摘要）与本地去重使用。
pub fn control_summary(control: &serde_json::Value) -> String {
    let kind = control.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "board" => {
            let size = control
                .get("size")
                .and_then(|x| x.as_u64())
                .unwrap_or(5);
            let mut coords: Vec<String> = Vec::new();
            if let Some(arr) = control.get("answer").and_then(|x| x.as_array()) {
                for p in arr {
                    if let Some(a) = p.as_array() {
                        if let (Some(r), Some(c)) = (
                            a.first().and_then(|x| x.as_u64()),
                            a.get(1).and_then(|x| x.as_u64()),
                        ) {
                            let label = coord_text(r, c);
                            if !coords.contains(&label) {
                                coords.push(label);
                            }
                        }
                    }
                }
            }
            let multi = control
                .get("multi")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            format!(
                "board {} 路；答案 {}；{}",
                size,
                if coords.is_empty() { "（无）".to_string() } else { coords.join(" ") },
                if multi { "多选" } else { "单选" }
            )
        }
        "choice" => {
            let opts = control
                .get("options")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let ans = control
                .get("answer")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim();
            format!(
                "choice；选项：{}；答案：{}",
                opts,
                if ans.is_empty() { "（无）" } else { ans }
            )
        }
        "text" => "text；开放作答".to_string(),
        _ => "未知控件".to_string(),
    }
}

/// 错因本条目：由该方向历史轮次聚合而来；`## 错因本` 段里的合并/移除覆盖不改轮次日志。
#[derive(Clone, serde::Serialize, Debug, PartialEq)]
pub struct NotebookEntry {
    pub tag: String,
    pub count: u32,
    pub last_error_point: String,
    /// 最近的具体错点（去重，最多 3 条，新的在前）。
    pub error_points: Vec<String>,
    pub last_seen: String,
}

/// 当前错点（日志视图用）：最近若干条带 error_point 的轮次。
#[derive(Clone, serde::Serialize, Debug, PartialEq)]
pub struct NotebookErrorPoint {
    pub ts: String,
    pub tag: String,
    pub error_point: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotebookOverrides {
    /// (old, new) 标签改名/合并
    pub merges: Vec<(String, String)>,
    /// 从错因本移除（不再展示/不再带入下一轮提示；轮次日志保留）
    pub removed: Vec<String>,
}

pub struct Log {
    pub goal: String,
    pub items: Vec<MapItem>,
    pub recent: Vec<String>,
    pub last_note: String,
    pub rounds: Vec<RoundRecord>,
}

fn empty_log() -> Log {
    Log {
        goal: String::new(),
        items: Vec::new(),
        recent: Vec::new(),
        last_note: String::new(),
        rounds: Vec::new(),
    }
}

fn read_log_text(name: &str) -> Option<String> {
    let path = log_path(name)?;
    read_text_recover(&path, looks_like_log)
}

pub fn parse_log(name: &str) -> Log {
    match read_log_text(name) {
        Some(t) => parse_log_text(&t),
        None => empty_log(),
    }
}

/// 纯文本解析（供导入预览等不落盘场景复用同一套规则）。
pub fn parse_log_text(text: &str) -> Log {
    let lines: Vec<&str> = text.split('\n').collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.trim_end_matches('\r')).collect();
    let (start, end) = map_bounds(&refs);

    let mut goal = String::new();
    for l in &refs {
        if let Some(g) = l.strip_prefix("目标：") {
            if goal.is_empty() {
                goal = g.trim().to_string();
            }
        }
    }

    let items: Vec<MapItem> = refs[start..end].iter().filter_map(|l| parse_item(*l)).collect();

    let mut recent: Vec<String> = Vec::new();
    let mut last_note = String::new();
    let mut rounds: Vec<RoundRecord> = Vec::new();
    let mut current: Option<RoundRecord> = None;
    for l in &refs {
        let t = l.trim();
        if t.starts_with("- 练的：") || t.starts_with("- 哪里不对：") {
            recent.push(t.to_string());
        }
        if let Some(v) = t.strip_prefix("- 哪里不对：") {
            last_note = v.trim().to_string();
        }
        if let Some(title) = l.strip_prefix("## ") {
            if let Some(mut r) = current.take() {
                if !r.task.is_empty() || !r.feedback.is_empty() || !r.did.is_empty() {
                    if r.ts.is_empty() {
                        r.ts = title.trim().to_string();
                    }
                    rounds.push(r);
                }
            }
            let title = title.trim();
            if !title.starts_with("地图") && !title.starts_with("错因本") {
                current = Some(RoundRecord {
                    ts: title.to_string(),
                    ..Default::default()
                });
            }
        } else if let Some(r) = current.as_mut() {
            if let Some(v) = t.strip_prefix("- 练的：") {
                r.task = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 我做的：") {
                r.did = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 哪里不对：") {
                r.feedback = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 判定：") {
                r.verdict = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- verifier：") {
                r.verifier = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 验证器：") {
                r.verifier = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 复盘：") {
                let txt = v.trim();
                if !txt.is_empty() {
                    r.review = txt.to_string();
                }
            } else if let Some(v) = t.strip_prefix("- 复盘（离线）：") {
                let txt = v.trim();
                if !txt.is_empty() {
                    r.review = format!("离线复盘（未调用模型）：{}", txt);
                }
            } else if let Some(v) = t.strip_prefix("- 归因：") {
                let v = v.trim();
                r.attribution = if v.contains("离线") {
                    "offline".into()
                } else if v.contains("未结构化") {
                    "unavailable".into()
                } else if v.contains("结构化") {
                    "structured".into()
                } else {
                    String::new()
                };
            } else if let Some(v) = t.strip_prefix("- 错因：") {
                let v = v.trim();
                if matches!(v, "" | "无" | "（无）" | "(无)") {
                    // 空标签/无错因统一忽略，不进入错因本。
                } else if let Some(rest) = v.strip_prefix('[') {
                    if let Some(end) = rest.find(']') {
                        let tag = normalize_tag(&rest[..end]);
                        let ep = rest[end + 1..]
                            .trim()
                            .trim_start_matches([':', '：', '-', '·', ' ', '　'])
                            .trim();
                        r.misconception = tag;
                        r.error_point = if matches!(ep, "无" | "（无）" | "(无)") {
                            String::new()
                        } else {
                            ep.to_string()
                        };
                    } else {
                        r.error_point = v.to_string();
                    }
                } else {
                    r.error_point = v.to_string();
                }
            } else if let Some(v) = t.strip_prefix("- 下一步：") {
                let v = v.trim();
                if !matches!(v, "无" | "（无）" | "(无)") {
                    r.next_focus = v.to_string();
                }
            } else if let Some(v) = t.strip_prefix("- 提示：") {
                let v = v.trim();
                if v == "无" || v.is_empty() {
                    // 明确标记未用提示；hint_count 由后续提示行兜底推断。
                } else if let Ok(n) = v.trim_end_matches('级').trim().parse::<u32>() {
                    r.hint_count = r.hint_count.max(n);
                }
            } else if let Some(v) = t.strip_prefix("- 地图项：") {
                let v = v.trim();
                let (idx_part, txt) = match v.split_once('·') {
                    Some((a, b)) => (a.trim(), b.trim()),
                    None => (v, ""),
                };
                if let Ok(n) = idx_part.parse::<usize>() {
                    if n >= 1 {
                        r.item_index = Some(n - 1);
                    }
                    r.item_text = txt.to_string();
                }
            } else if let Some(v) = t.strip_prefix("- 轮次：") {
                let v = v.trim();
                r.round_kind = if v.contains("巩固") {
                    ROUND_KIND_CONSOLIDATION.to_string()
                } else if v.contains("再练") {
                    ROUND_KIND_RETRY.to_string()
                } else {
                    String::new()
                };
            } else if let Some(v) = t.strip_prefix("- 变式：") {
                let v = v.trim();
                let mut parts = v.split('·');
                r.variant = parts.next().unwrap_or("").trim().to_string();
                r.variant_prompt = parts.next().unwrap_or("").trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 控件：") {
                r.control_summary = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 策略：") {
                let v = v.trim();
                let mut parts = v.split('·');
                let ver = parts.next().unwrap_or("").trim();
                if !ver.is_empty() {
                    r.policy_version = ver.to_string();
                }
                if let Some(rest) = v.split("提示上限").nth(1) {
                    let digits: String = rest
                        .trim()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if let Ok(n) = digits.parse::<u32>() {
                        r.hint_budget = n;
                    }
                }
            } else if let Some(v) = t.strip_prefix("- 步骤：") {
                r.step_id = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("- 单元：") {
                r.unit_id = v.trim().to_string();
            } else if let Some(rest) = t.strip_prefix("- 提示 ") {
                if let Some((head, body)) = rest.split_once('：') {
                    let level_digits: String =
                        head.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(level) = level_digits.parse::<u32>() {
                        let text = body.trim().to_string();
                        if !text.is_empty() {
                            let source = if head.contains('离') {
                                "offline"
                            } else if head.contains('滤') {
                                "filtered"
                            } else {
                                "model"
                            };
                            r.hints.push(RoundHint {
                                level,
                                text,
                                source: source.to_string(),
                            });
                            r.hint_count = r.hint_count.max(level);
                        }
                    }
                }
            }
        }
    }
    if let Some(r) = current.take() {
        if !r.task.is_empty() || !r.feedback.is_empty() || !r.did.is_empty() {
            rounds.push(r);
        }
    }
    // 旧日志里没有 `## 时间` 标题的轮次不进入 rounds（仍通过 recent/last_note 保留兼容）。
    if recent.len() > RECENT_LIMIT {
        recent = recent[recent.len() - RECENT_LIMIT..].to_vec();
    }

    Log {
        goal,
        items,
        recent,
        last_note,
        rounds,
    }
}

pub fn next_item(name: &str) -> Option<(usize, String)> {
    let items = parse_log(name).items;
    let idx = items
        .iter()
        .position(|i| i.state == " ")
        .or_else(|| items.iter().position(|i| i.state == "·"))?;
    items.get(idx).map(|i| (idx, i.text.clone()))
}

fn round_matches_item(r: &RoundRecord, idx: usize, item_text: &str) -> bool {
    let Some(ri) = r.item_index else {
        return false;
    };
    if ri != idx {
        return false;
    }
    if !r.item_text.trim().is_empty() {
        return r.item_text.trim() == item_text.trim();
    }
    true
}

fn last_round_pos_for_item(log: &Log, idx: usize, item_text: &str) -> Option<usize> {
    log.rounds
        .iter()
        .rposition(|r| round_matches_item(r, idx, item_text))
}

/// D4：当前地图项最近一次练习记录（用于变式 prompt 带入上一次题面/作答/控件摘要）。
/// 旧日志没有任何 `- 地图项：` 行时，若该项已练过（状态 `·`/`x`），回退到最近一轮，保持兼容。
#[allow(dead_code)]
pub fn previous_round_for_item<'a>(log: &'a Log, idx: usize, item_text: &str) -> Option<&'a RoundRecord> {
    if let Some(pos) = last_round_pos_for_item(log, idx, item_text) {
        return log.rounds.get(pos);
    }
    if log.rounds.iter().any(|r| r.item_index.is_some()) {
        return None;
    }
    let state = log.items.get(idx).map(|i| i.state.as_str()).unwrap_or("");
    if state == "·" || state == "x" {
        log.rounds.last()
    } else {
        None
    }
}

/// D4 轻量巩固队列（纯轮次、本地确定性，不依赖日期）：
/// 1) 已通过（`[x]`）的地图项在通过后隔 CONSOLIDATION_GAPS（2 轮）首次到期巩固，
///    巩固再次通过后隔 5 轮到期第二次；两次完成后不再重复安排。
/// 2) 判「再练」（`[·]`）的项保持 due，按轮次尽快回到变式。
/// 3) 未学项（`[ ]`）不会被饿死：若上一轮已经是 due 项（变式/巩固），本轮优先回到未学项；
///    若没有 due 项，则完全沿用既有顺序（先 `[ ]` 再 `[·]`）。
pub fn select_next_round(log: &Log) -> Option<Selection> {
    let items = &log.items;
    if items.is_empty() {
        return None;
    }
    let any_unlearned = items.iter().any(|i| i.state == " ");
    let last_was_due = log
        .rounds
        .last()
        .map(|r| {
            r.round_kind == ROUND_KIND_RETRY || r.round_kind == ROUND_KIND_CONSOLIDATION
        })
        .unwrap_or(false);
    let allow_due = !any_unlearned || !last_was_due;

    if allow_due {
        let mut due: Vec<(usize, usize, usize)> = Vec::new(); // (idx, rounds_since, stage)
        for (idx, item) in items.iter().enumerate() {
            if item.state != "x" {
                continue;
            }
            let Some(prev_pos) = last_round_pos_for_item(log, idx, &item.text) else {
                continue;
            };
            let cons_done = log
                .rounds
                .iter()
                .filter(|r| {
                    r.round_kind == ROUND_KIND_CONSOLIDATION
                        && round_matches_item(r, idx, &item.text)
                })
                .count();
            let Some(&gap) = CONSOLIDATION_GAPS.get(cons_done) else {
                continue;
            };
            let rounds_since = log.rounds.len().saturating_sub(prev_pos + 1);
            if rounds_since >= gap {
                due.push((idx, rounds_since, cons_done));
            }
        }
        // 到期最久的优先，并列取地图下标小者，保证确定性。
        due.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if let Some(&(idx, _, stage)) = due.first() {
            return Some(Selection {
                index: idx,
                text: items[idx].text.clone(),
                kind: ROUND_KIND_CONSOLIDATION.to_string(),
                reason: "due-consolidation".to_string(),
                consolidation_stage: stage,
            });
        }
        if let Some((idx, item)) = items.iter().enumerate().find(|(_, i)| i.state == "·") {
            return Some(Selection {
                index: idx,
                text: item.text.clone(),
                kind: ROUND_KIND_RETRY.to_string(),
                reason: "due-retry".to_string(),
                consolidation_stage: 0,
            });
        }
    }
    if let Some(idx) = items.iter().position(|i| i.state == " ") {
        return Some(Selection {
            index: idx,
            text: items[idx].text.clone(),
            kind: ROUND_KIND_NORMAL.to_string(),
            reason: "normal".to_string(),
            consolidation_stage: 0,
        });
    }
    if let Some(idx) = items.iter().position(|i| i.state == "·") {
        return Some(Selection {
            index: idx,
            text: items[idx].text.clone(),
            kind: ROUND_KIND_RETRY.to_string(),
            reason: "normal-retry".to_string(),
            consolidation_stage: 0,
        });
    }
    None
}

pub fn list_directions() -> Vec<Direction> {
    let dir = logs_dir();
    let mut names: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("md") {
                if let Some(stem) = p.file_stem().and_then(|x| x.to_str()) {
                    if !stem.is_empty() {
                        names.push(stem.to_string());
                    }
                }
            }
        }
    }
    names.sort();
    names.dedup();
    let active = settings().active;
    names
        .into_iter()
        .map(|name| {
            let log = parse_log(&name);
            let done = log.items.iter().filter(|i| i.state == "x").count() as u32;
            let total = log.items.len() as u32;
            Direction {
                active: name == active,
                name,
                goal: log.goal,
                done,
                total,
                last_note: log.last_note,
            }
        })
        .collect()
}

pub fn current_direction() -> String {
    let active = settings().active;
    if active.is_empty() {
        return String::new();
    }
    match log_path(&active) {
        Some(p) if p.exists() => active,
        _ => String::new(),
    }
}

pub fn direction_exists(name: &str) -> bool {
    log_path(name).map(|p| p.exists()).unwrap_or(false)
}

/// 从真实 md 日志派生方向上下文：最近一轮的卡点/错因 + 地图进度/当前项。
/// 无历史时给出诚实的空状态，不编造记录；重命名/切换/导入后自动反映。
pub fn direction_context(name: &str) -> DirectionContext {
    if name.trim().is_empty() {
        return DirectionContext::default();
    }
    let log = parse_log(name);
    let done = log.items.iter().filter(|i| i.state == "x").count() as u32;
    let total = log.items.len() as u32;
    let current_idx = log
        .items
        .iter()
        .position(|i| i.state == " ")
        .or_else(|| log.items.iter().position(|i| i.state == "·"));
    let current_item = current_idx
        .and_then(|i| log.items.get(i))
        .map(|i| i.text.clone())
        .unwrap_or_default();
    let progress = if total == 0 {
        "进度 0/0 · 暂无地图".to_string()
    } else if !current_item.is_empty() {
        format!(
            "进度 {}/{} · 当前：{}",
            done,
            total,
            cap_chars(&one_line(&current_item, " "), 28)
        )
    } else if done >= total {
        format!("进度 {}/{} · 地图已完成", done, total)
    } else {
        format!("进度 {}/{} · 暂无可开始的地图项", done, total)
    };

    let mut last_stall = String::new();
    let mut last_ts = String::new();
    if let Some(r) = log.rounds.last() {
        last_ts = r.ts.trim().to_string();
        let tag = r.misconception.trim();
        let ep = r.error_point.trim();
        let raw = if !tag.is_empty() && !ep.is_empty() {
            format!("[{}] {}", tag, ep)
        } else if !tag.is_empty() {
            tag.to_string()
        } else if !ep.is_empty() {
            ep.to_string()
        } else if r.verdict.trim().starts_with('过') {
            "本轮无明显卡点（判定：过）".to_string()
        } else if !r.feedback.trim().is_empty() {
            r.feedback.trim().to_string()
        } else if !r.task.trim().is_empty() {
            format!("最近练习：{}", r.task.trim())
        } else {
            String::new()
        };
        last_stall = cap_chars(&one_line(&raw, " "), 56);
    } else if !log.last_note.trim().is_empty() {
        last_stall = cap_chars(&one_line(&log.last_note, " "), 56);
    }
    let has_history = !log.rounds.is_empty() || !log.last_note.trim().is_empty();
    let summary = if has_history {
        format!(
            "上次卡点：{} · 当前进度：{}",
            if last_stall.is_empty() { "暂无记录" } else { &last_stall },
            progress
        )
    } else {
        format!(
            "上次卡点：还没有记录（先完成第一轮） · 当前进度：{}",
            progress
        )
    };
    DirectionContext {
        has_history,
        summary: one_line(&summary, " "),
        last_stall,
        progress,
        current_item,
        done,
        total,
        last_round_ts: last_ts,
    }
}

pub fn set_current(name: &str) {
    let mut s = settings();
    s.active = if name.is_empty() {
        String::new()
    } else {
        safe_name(name)
    };
    let _ = save_settings(&s);
}

pub fn ensure_direction(name: &str, goal: &str, map: &[String]) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let dir = logs_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建日志目录失败：{}", e))?;
    let path = dir.join(format!("{}.md", safe));
    if path.exists() {
        return Ok(());
    }
    let mut out = format!("# forge - {}\n\n目标：{}\n\n{}\n", safe, one_line(goal, " "), MARK);
    for t in map {
        let c = clean_task(t);
        if !c.is_empty() {
            out.push_str(&format!("- [ ] {}\n", c));
        }
    }
    atomic_write(&path, out.as_bytes()).map_err(|e| format!("写日志失败：{}", e))
}

pub fn set_item_state(name: &str, index: usize, state: &str) -> Result<(), String> {
    if !matches!(state, " " | "x" | "·" | "s") {
        return Err("非法地图项状态".into());
    }
    let path = log_path(name).ok_or_else(|| "方向名无效".to_string())?;
    let text = read_text_recover(&path, looks_like_log).ok_or_else(|| "找不到方向日志".to_string())?;
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.trim_end_matches('\r')).collect();
    let (start, end) = map_bounds(&refs);
    let mut n = 0usize;
    let mut changed = false;
    for i in start..end {
        let line = lines[i].trim_end_matches('\r').to_string();
        if parse_item(&line).is_none() {
            continue;
        }
        if n == index {
            if let Some(rest) = line.strip_prefix("- [") {
                let mut cs = rest.chars();
                if cs.next().is_some() {
                    let tail = cs.as_str();
                    if tail.starts_with("] ") {
                        let st = if state == " " { ' ' } else { state.chars().next().unwrap() };
                        lines[i] = format!("- [{}]{}", st, &tail[1..]);
                        changed = true;
                    }
                }
            }
            break;
        }
        n += 1;
    }
    if !changed {
        return Err("找不到该地图项".into());
    }
    atomic_write(&path, lines.join("\n").as_bytes()).map_err(|e| format!("写日志失败：{}", e))
}

/// 只改第 index 个地图项的状态字符，其余字节原样保留。
pub fn mark_item(name: &str, index: usize, passed: bool) {
    let _ = set_item_state(name, index, if passed { "x" } else { "·" });
}

fn append_round_text(
    name: &str,
    task: &str,
    did: &str,
    feedback: &str,
    verdict: Option<&str>,
    verifier: Option<&str>,
    hints: &[RoundHint],
    attribution: Option<&RoundAttribution>,
    meta: Option<&RoundMeta>,
) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = log_path(&safe).ok_or_else(|| "日志路径无效".to_string())?;
    if !path.exists() {
        ensure_direction(&safe, "", &[])?;
    }
    let existing = read_text_recover(&path, looks_like_log).unwrap_or_default();
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    let mut block = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        block.push('\n');
    }
    block.push_str(&format!(
        "\n## {}\n- 练的：{}\n- 我做的：{}\n- 哪里不对：{}\n",
        ts,
        one_line(task, " "),
        one_line(did, " / "),
        one_line(feedback, " / ")
    ));
    if let Some(v) = verdict {
        if !v.trim().is_empty() {
            block.push_str(&format!("- 判定：{}\n", one_line(v, " ")));
        }
    }
    if let Some(v) = verifier {
        if !v.trim().is_empty() {
            block.push_str(&format!("- verifier：{}\n", one_line(v, " ")));
        }
    }
    if let Some(m) = meta {
        if let Some(idx) = m.item_index {
            block.push_str(&format!(
                "- 地图项：{} · {}\n",
                idx + 1,
                one_line(&m.item_text, " ")
            ));
        }
        match m.round_kind.as_str() {
            ROUND_KIND_CONSOLIDATION => block.push_str("- 轮次：巩固 · 变式\n"),
            ROUND_KIND_RETRY => block.push_str("- 轮次：再练 · 变式\n"),
            _ => {}
        }
        let variant = m.variant.trim();
        if !variant.is_empty() {
            block.push_str(&format!("- 变式：{}", one_line(variant, " ")));
            let pv = one_line(&m.variant_prompt, " ");
            if !pv.is_empty() {
                block.push_str(&format!(" · {}", pv));
            }
            block.push('\n');
        }
        let ctl = one_line(&m.control_summary, " ");
        if !ctl.is_empty() {
            block.push_str(&format!("- 控件：{}\n", ctl));
        }
        let pv = one_line(&m.policy_version, " ");
        if !pv.is_empty() {
            if m.hint_budget > 0 {
                block.push_str(&format!("- 策略：{} · 提示上限 {} 级\n", pv, m.hint_budget));
            } else {
                block.push_str(&format!("- 策略：{}\n", pv));
            }
        }
        if !m.unit_id.trim().is_empty() {
            block.push_str(&format!("- 单元：{}\n", one_line(&m.unit_id, " ")));
        }
        if !m.step_id.trim().is_empty() {
            block.push_str(&format!("- 步骤：{}\n", one_line(&m.step_id, " ")));
        }
    }
    if let Some(a) = attribution {
        match a.status.as_str() {
            "structured" => {
                block.push_str("- 归因：结构化\n");
                let ep = one_line(&a.error_point, " ");
                let tag = normalize_tag(&a.misconception);
                if !tag.is_empty() {
                    if ep.is_empty() {
                        block.push_str(&format!("- 错因：[{}]\n", tag));
                    } else {
                        block.push_str(&format!("- 错因：[{}] {}\n", tag, ep));
                    }
                } else if !ep.is_empty() {
                    // 没有标签时仍保留具体错点；错因本会忽略空标签，不伪造成误解。
                    block.push_str(&format!("- 错因：{}\n", ep));
                }
                let nf = one_line(&a.next_focus, " ");
                if !nf.is_empty() {
                    block.push_str(&format!("- 下一步：{}\n", nf));
                }
            }
            "unavailable" => block.push_str("- 归因：未结构化\n"),
            "offline" => block.push_str("- 归因：离线未归因\n"),
            _ => {}
        }
    }
    if hints.is_empty() {
        block.push_str("- 提示：无\n");
    } else {
        block.push_str(&format!("- 提示：{} 级\n", hints.len()));
        for (i, h) in hints.iter().enumerate() {
            let level = if h.level == 0 { (i + 1) as u32 } else { h.level };
            let tag = match h.source.as_str() {
                "offline" => "（离线）",
                "filtered" => "（已过滤）",
                _ => "",
            };
            block.push_str(&format!(
                "- 提示 {}{}：{}\n",
                level,
                tag,
                one_line(&h.text, " ")
            ));
        }
    }
    // `## 错因本` 段保持在日志末尾：新轮次插在它前面，手改/合并覆盖不会被轮次覆盖。
    let nb_pos = existing.find("\n## 错因本").or_else(|| {
        if existing.starts_with("## 错因本") { Some(0) } else { None }
    });
    let combined = match nb_pos {
        Some(pos) => {
            let mut head = existing[..pos].trim_end_matches('\n').to_string();
            let tail = &existing[pos..];
            if !head.is_empty() {
                head.push('\n');
            }
            let mut blk = block;
            if !blk.starts_with('\n') {
                blk.insert(0, '\n');
            }
            format!("{}{}{}", head, blk, tail)
        }
        None => format!("{}{}", existing, block),
    };
    atomic_write(&path, combined.as_bytes()).map_err(|e| format!("写日志失败：{}", e))
}

pub fn append_round(name: &str, task: &str, did: &str, feedback: &str) -> Result<(), String> {
    append_round_text(name, task, did, feedback, None, None, &[], None, None)
}

pub fn append_round_meta(
    name: &str,
    task: &str,
    did: &str,
    feedback: &str,
    verdict: &str,
    verifier: &str,
) -> Result<(), String> {
    append_round_text(
        name,
        task,
        did,
        feedback,
        Some(verdict),
        Some(verifier),
        &[],
        None,
        None,
    )
}

/// 写入一轮并附带本轮用过的提示（写进同一个 `## 时间` 块，旧格式兼容）。
pub fn append_round_with_hints(
    name: &str,
    task: &str,
    did: &str,
    feedback: &str,
    verdict: &str,
    verifier: &str,
    hints: &[RoundHint],
) -> Result<(), String> {
    append_round_text(
        name,
        task,
        did,
        feedback,
        Some(verdict),
        Some(verifier),
        hints,
        None,
        None,
    )
}

/// 写入一轮并附带结构化错因归因（可选行；旧格式/离线也有明确标记）。
pub fn append_round_with_context(
    name: &str,
    task: &str,
    did: &str,
    feedback: &str,
    verdict: &str,
    verifier: &str,
    hints: &[RoundHint],
    attribution: Option<&RoundAttribution>,
) -> Result<(), String> {
    append_round_text(
        name,
        task,
        did,
        feedback,
        Some(verdict),
        Some(verifier),
        hints,
        attribution,
        None,
    )
}

/// D4：写入一轮并附带地图项/变式元数据（可选行；旧日志没有这些行仍可解析）。
pub fn append_round_with_meta(
    name: &str,
    task: &str,
    did: &str,
    feedback: &str,
    verdict: &str,
    verifier: &str,
    hints: &[RoundHint],
    attribution: Option<&RoundAttribution>,
    meta: &RoundMeta,
) -> Result<(), String> {
    append_round_text(
        name,
        task,
        did,
        feedback,
        Some(verdict),
        Some(verifier),
        hints,
        attribution,
        Some(meta),
    )
}

/// 把判后复盘写进最近一轮的 `## 时间` 块（`- 复盘：...`）；找不到轮次则报错。
pub fn append_round_review(name: &str, review: &str) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = log_path(&safe).ok_or_else(|| "日志路径无效".to_string())?;
    let text = read_text_recover(&path, looks_like_log).ok_or_else(|| "找不到方向日志".to_string())?;
    let review_line = format!("- 复盘：{}", one_line(review, " / "));
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let header = lines
        .iter()
        .rposition(|l| {
            let t = l.trim_start();
            t.starts_with("## ") && !t.starts_with("## 地图") && !t.starts_with("## 错因本")
        })
        .ok_or_else(|| "还没有可复盘的轮次".to_string())?;
    let block_end = (header + 1..lines.len())
        .find(|&j| lines[j].trim_start().starts_with("## "))
        .unwrap_or(lines.len());
    // 已有复盘行就替换（含旧格式 `- 复盘（离线）：`），避免重复写。
    if let Some(i) = (header + 1..block_end).find(|&j| {
        let t = lines[j].trim();
        t.starts_with("- 复盘：") || t.starts_with("- 复盘（离线）：")
    }) {
        lines[i] = review_line;
    } else {
        let mut ins = block_end;
        while ins > header + 1 && lines[ins - 1].trim().is_empty() {
            ins -= 1;
        }
        lines.insert(ins, review_line);
    }
    atomic_write(&path, lines.join("\n").as_bytes()).map_err(|e| format!("写日志失败：{}", e))
}

// ---------------------------------------------------------------- 错因本（按方向聚合 + 手改覆盖）

fn parse_bracket_tag(raw: &str) -> String {
    let t = raw.trim();
    let inner = if let Some(rest) = t.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else if let Some(rest) = t.strip_prefix('【') {
        rest.split('】').next().unwrap_or(rest)
    } else {
        t
    };
    normalize_tag(inner)
}

/// 读取 md 末尾 `## 错因本` 段里的合并/移除覆盖；只影响汇总与下一轮提示，不改轮次日志。
pub fn parse_notebook_overrides(name: &str) -> NotebookOverrides {
    let mut ov = NotebookOverrides::default();
    let Some(text) = read_log_text(name) else {
        return ov;
    };
    let mut in_notebook = false;
    for line in text.split('\n') {
        let t = line.trim_end_matches('\r').trim();
        if let Some(title) = t.strip_prefix("## ") {
            in_notebook = title.trim().starts_with("错因本");
            continue;
        }
        if !in_notebook {
            continue;
        }
        if let Some(v) = t
            .strip_prefix("- 合并：")
            .or_else(|| t.strip_prefix("- 改名："))
        {
            let parts = v
                .split_once("=>")
                .or_else(|| v.split_once('→'))
                .or_else(|| v.split_once("->"));
            if let Some((old, new)) = parts {
                let old = parse_bracket_tag(old);
                let new = parse_bracket_tag(new);
                if !old.is_empty() && !new.is_empty() {
                    ov.merges.push((old, new));
                }
            }
        } else if let Some(v) = t
            .strip_prefix("- 移除：")
            .or_else(|| t.strip_prefix("- 删除："))
            .or_else(|| t.strip_prefix("- 忽略："))
        {
            let tag = parse_bracket_tag(v);
            if !tag.is_empty() {
                ov.removed.push(tag);
            }
        }
    }
    ov
}

fn resolve_tag(tag: &str, ov: &NotebookOverrides) -> String {
    let mut cur = normalize_tag(tag);
    for _ in 0..16 {
        let next = ov
            .merges
            .iter()
            .rev()
            .find(|(old, _)| old == &cur)
            .map(|(_, new)| normalize_tag(new))
            .unwrap_or_default();
        if next.is_empty() || next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn notebook_removed(ov: &NotebookOverrides) -> Vec<String> {
    let mut out = Vec::new();
    for r in &ov.removed {
        let t = normalize_tag(r);
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

fn sort_notebook(entries: &mut [NotebookEntry]) {
    entries.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.last_seen.cmp(&a.last_seen))
            .then_with(|| a.tag.cmp(&b.tag))
    });
}

/// 按方向聚合错因本：只统计非空误解标签，应用合并/移除覆盖；默认频率降序、最近优先、标签升序。
pub fn notebook_entries(name: &str) -> Vec<NotebookEntry> {
    let log = parse_log(name);
    let ov = parse_notebook_overrides(name);
    let removed = notebook_removed(&ov);
    let mut entries: Vec<NotebookEntry> = Vec::new();
    for r in &log.rounds {
        let raw = normalize_tag(&r.misconception);
        if raw.is_empty() {
            continue;
        }
        let tag = resolve_tag(&raw, &ov);
        if tag.is_empty() || removed.iter().any(|x| x == &tag) {
            continue;
        }
        let ep = r.error_point.trim().to_string();
        if let Some(e) = entries.iter_mut().find(|e| e.tag == tag) {
            e.count = e.count.saturating_add(1);
            if !r.ts.trim().is_empty() {
                e.last_seen = r.ts.trim().to_string();
            }
            if !ep.is_empty() {
                e.last_error_point = ep.clone();
                e.error_points.retain(|x| x != &ep);
                e.error_points.insert(0, ep);
                e.error_points.truncate(3);
            }
        } else {
            let mut error_points = Vec::new();
            if !ep.is_empty() {
                error_points.push(ep.clone());
            }
            entries.push(NotebookEntry {
                tag,
                count: 1,
                last_error_point: ep,
                error_points,
                last_seen: r.ts.trim().to_string(),
            });
        }
    }
    sort_notebook(&mut entries);
    entries
}

/// 错因本聚合标签对应的来源轮次（1-based，按日志顺序）；与 notebook_entries 使用同一套合并/移除覆盖。
pub fn misconception_round_refs(name: &str) -> Vec<(String, Vec<usize>)> {
    let log = parse_log(name);
    let ov = parse_notebook_overrides(name);
    let removed = notebook_removed(&ov);
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (idx, r) in log.rounds.iter().enumerate() {
        let raw = normalize_tag(&r.misconception);
        if raw.is_empty() {
            continue;
        }
        let tag = resolve_tag(&raw, &ov);
        if tag.is_empty() || removed.iter().any(|x| x == &tag) {
            continue;
        }
        if let Some((_, rounds)) = out.iter_mut().find(|(t, _)| t == &tag) {
            rounds.push(idx + 1);
        } else {
            out.push((tag, vec![idx + 1]));
        }
    }
    out
}

/// 当前错点：最近 5 条带具体错点的轮次（已应用错因本移除覆盖）。
pub fn current_error_points(name: &str) -> Vec<NotebookErrorPoint> {
    let log = parse_log(name);
    let ov = parse_notebook_overrides(name);
    let removed = notebook_removed(&ov);
    let mut out = Vec::new();
    for r in log.rounds.iter().rev() {
        let ep = r.error_point.trim();
        if ep.is_empty() {
            continue;
        }
        let tag = if r.misconception.trim().is_empty() {
            String::new()
        } else {
            resolve_tag(&r.misconception, &ov)
        };
        if !tag.is_empty() && removed.iter().any(|x| x == &tag) {
            continue;
        }
        out.push(NotebookErrorPoint {
            ts: r.ts.clone(),
            tag,
            error_point: ep.to_string(),
        });
        if out.len() >= 5 {
            break;
        }
    }
    out
}

pub const FEED_FORWARD_MAX_TAGS: usize = 3;
pub const FEED_FORWARD_MAX_CHARS: usize = 180;

/// 下一轮出题注入用的紧凑摘要：确定性选择（频率降序→最近优先→标签升序）、最多 3 个标签、总字数封顶。
pub fn build_misconception_feed(entries: &[NotebookEntry]) -> String {
    let mut sorted = entries.to_vec();
    sort_notebook(&mut sorted);
    let mut out = String::new();
    let mut used = 0usize;
    for e in sorted {
        if used >= FEED_FORWARD_MAX_TAGS {
            break;
        }
        let tag = normalize_tag(&e.tag);
        if tag.is_empty() {
            continue;
        }
        let mut line = format!("- {}（错 {} 次）", cap_chars(&tag, MAX_TAG_CHARS), e.count.max(1));
        let ep = e.last_error_point.trim();
        if !ep.is_empty() {
            line.push_str(&format!("：{}", cap_chars(ep, 28)));
        }
        let current_len = out.chars().count();
        let sep_len = if out.is_empty() { 0 } else { 1 };
        let line_len = line.chars().count();
        if current_len + sep_len + line_len > FEED_FORWARD_MAX_CHARS {
            if out.is_empty() {
                out.push_str(&cap_chars(&line, FEED_FORWARD_MAX_CHARS));
            }
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
        used += 1;
    }
    out
}

pub fn misconception_feed(name: &str) -> String {
    build_misconception_feed(&notebook_entries(name))
}

fn bracket_tag(tag: &str) -> String {
    format!("[{}]", normalize_tag(tag))
}

fn write_notebook_overrides(name: &str, ov: &NotebookOverrides) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = log_path(&safe).ok_or_else(|| "日志路径无效".to_string())?;
    if !path.exists() {
        ensure_direction(&safe, "", &[])?;
    }
    let text = read_text_recover(&path, looks_like_log).unwrap_or_default();
    let lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let mut section: Vec<String> = Vec::new();
    let merges: Vec<(String, String)> = ov
        .merges
        .iter()
        .filter_map(|(o, n)| {
            let o = normalize_tag(o);
            let n = normalize_tag(n);
            if o.is_empty() || n.is_empty() || o == n {
                None
            } else {
                Some((o, n))
            }
        })
        .collect();
    let removed = notebook_removed(ov);
    if !merges.is_empty() || !removed.is_empty() {
        section.push("## 错因本".to_string());
        for (o, n) in merges {
            section.push(format!("- 合并：{} => {}", bracket_tag(&o), bracket_tag(&n)));
        }
        for r in removed {
            section.push(format!("- 移除：{}", bracket_tag(&r)));
        }
    }
    let header = lines
        .iter()
        .position(|l| l.trim_start().starts_with("## 错因本"));
    let new_lines = match header {
        Some(i) => {
            let end = (i + 1..lines.len())
                .find(|&j| lines[j].trim_start().starts_with("## "))
                .unwrap_or(lines.len());
            let mut out: Vec<String> = Vec::new();
            out.extend_from_slice(&lines[..i]);
            if !section.is_empty() {
                out.extend(section.clone());
                if end < lines.len() {
                    out.push(String::new());
                }
            }
            out.extend_from_slice(&lines[end..]);
            out
        }
        None => {
            if section.is_empty() {
                return Ok(());
            }
            let mut out: Vec<String> = lines.clone();
            while out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
                out.pop();
            }
            if !out.is_empty() {
                out.push(String::new());
            }
            out.extend(section);
            out.push(String::new());
            out
        }
    };
    atomic_write(&path, new_lines.join("\n").as_bytes())
        .map_err(|e| format!("写日志失败：{}", e))
}

/// 手改/合并错因本标签：持久化为 md 的 `## 错因本` 覆盖行；轮次日志原样保留。
pub fn rename_misconception(name: &str, old_tag: &str, new_tag: &str) -> Result<(), String> {
    let old = normalize_tag(old_tag);
    let new = normalize_tag(new_tag);
    if old.is_empty() {
        return Err("原错因标签无效".into());
    }
    if new.is_empty() {
        return Err("新错因标签不能为空".into());
    }
    if old == new {
        return Ok(());
    }
    let entries = notebook_entries(name);
    if !entries.iter().any(|e| e.tag == old) {
        return Err("错因本中没有这个标签".into());
    }
    let mut ov = parse_notebook_overrides(name);
    if resolve_tag(&new, &ov) == old {
        return Err("不能合并成循环".into());
    }
    ov.merges.retain(|(o, _)| normalize_tag(o) != old);
    ov.removed
        .retain(|t| normalize_tag(t) != new && normalize_tag(t) != old);
    ov.merges.push((old, new));
    write_notebook_overrides(name, &ov)
}

/// 从错因本移除标签：不再展示/不再带入下一轮提示；历史轮次日志保留不动。
pub fn remove_misconception(name: &str, tag: &str) -> Result<(), String> {
    let tag = normalize_tag(tag);
    if tag.is_empty() {
        return Err("错因标签无效".into());
    }
    let entries = notebook_entries(name);
    if !entries.iter().any(|e| e.tag == tag) {
        return Err("错因本中没有这个标签".into());
    }
    let mut ov = parse_notebook_overrides(name);
    if !ov.removed.iter().any(|t| normalize_tag(t) == tag) {
        ov.removed.push(tag);
    }
    write_notebook_overrides(name, &ov)
}

/// 当前方向被移除的标签（UI 展示 + 可恢复）；不改轮次日志。
pub fn removed_misconceptions(name: &str) -> Vec<String> {
    let ov = parse_notebook_overrides(name);
    notebook_removed(&ov)
}

/// D2 遗留修复：恢复已移除标签（删掉对应的 `- 移除：[标签]` 覆盖行），
/// 保留全部 rename/merge 链；恢复后按现有聚合/当前错点/feed-forward 语义重新出现。
pub fn restore_misconception(name: &str, tag: &str) -> Result<(), String> {
    let tag = normalize_tag(tag);
    if tag.is_empty() {
        return Err("错因标签无效".into());
    }
    let mut ov = parse_notebook_overrides(name);
    let before = ov.removed.len();
    ov.removed.retain(|t| normalize_tag(t) != tag);
    if ov.removed.len() == before {
        return Err("错因本中没有这个被移除的标签".into());
    }
    write_notebook_overrides(name, &ov)
}

pub fn replace_map(name: &str, map: &[String]) -> Result<(), String> {
    let safe = safe_name(name);
    let path = log_path(&safe).ok_or_else(|| "方向名无效".to_string())?;
    let text = read_text_recover(&path, looks_like_log).ok_or_else(|| "找不到方向日志".to_string())?;
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let refs: Vec<&str> = lines.iter().map(|l| l.trim_end_matches('\r')).collect();
    let new_items: Vec<String> = map
        .iter()
        .map(|t| clean_task(t))
        .filter(|t| !t.is_empty())
        .map(|t| format!("- [ ] {}", t))
        .collect();
    if new_items.is_empty() {
        return Err("地图项不能为空".into());
    }
    if let Some(i) = refs.iter().position(|l| l.trim_start().starts_with("## 地图")) {
        let start = i + 1;
        let end = (start..refs.len())
            .find(|&j| refs[j].trim_start().starts_with("## "))
            .unwrap_or(refs.len());
        let mut out: Vec<String> = Vec::new();
        out.extend_from_slice(&lines[..start]);
        out.extend(new_items);
        out.extend_from_slice(&lines[end..]);
        lines = out;
    } else {
        if !lines.last().map(|l| l.is_empty()).unwrap_or(true) {
            lines.push(String::new());
        }
        lines.push(MARK.to_string());
        lines.extend(new_items);
        lines.push(String::new());
    }
    atomic_write(&path, lines.join("\n").as_bytes()).map_err(|e| format!("写日志失败：{}", e))
}

pub fn rename_direction(old_name: &str, new_name: &str) -> Result<String, String> {
    let old_safe = safe_name(old_name);
    let new_safe = safe_name(new_name);
    if new_safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    if old_safe.is_empty() {
        return Err("原方向名无效".into());
    }
    if old_safe == new_safe {
        return Ok(new_safe);
    }
    let dir = logs_dir();
    let old_path = dir.join(format!("{}.md", old_safe));
    let new_path = dir.join(format!("{}.md", new_safe));
    if !old_path.exists() {
        return Err("原方向不存在".into());
    }
    if new_path.exists() {
        return Err("已存在同名方向".into());
    }
    rename_replace(&old_path, &new_path).map_err(|e| format!("重命名失败：{}", e))?;
    let old_bak = backup_path(&old_path);
    let new_bak = backup_path(&new_path);
    if old_bak.exists() {
        let _ = rename_replace(&old_bak, &new_bak);
    }
    // 阶段复盘报告跟随方向重命名（独立文件，不改轮次日志）。
    if let (Some(old_rep), Some(new_rep)) = (report_path(&old_safe), report_path(&new_safe)) {
        if old_rep.exists() {
            let _ = rename_replace(&old_rep, &new_rep);
        }
        let old_rep_bak = backup_path(&old_rep);
        let new_rep_bak = backup_path(&new_rep);
        if old_rep_bak.exists() {
            let _ = rename_replace(&old_rep_bak, &new_rep_bak);
        }
    }
    // 重命名属于「清 pending」场景：旧/新方向的当前轮状态都清掉，避免运行态串名。
    clear_pending(&old_safe);
    clear_pending(&new_safe);
    rename_agent_dir(&old_safe, &new_safe);
    let mut s = settings();
    if s.active == old_safe {
        s.active = new_safe.clone();
        save_settings(&s)?;
    }
    Ok(new_safe)
}

pub fn delete_direction(name: &str) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = log_path(&safe).ok_or_else(|| "方向名无效".to_string())?;
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("删除日志失败：{}", e))?;
    }
    let bak = backup_path(&path);
    if bak.exists() {
        let _ = std::fs::remove_file(&bak);
    }
    let _ = std::fs::remove_file(tmp_path(&path, "write"));
    if let Some(rep) = report_path(&safe) {
        if rep.exists() {
            let _ = std::fs::remove_file(&rep);
        }
        let rep_bak = backup_path(&rep);
        if rep_bak.exists() {
            let _ = std::fs::remove_file(&rep_bak);
        }
        let _ = std::fs::remove_file(tmp_path(&rep, "write"));
        let _ = std::fs::remove_file(tmp_path(&rep, "bak"));
    }
    clear_pending(&safe);
    clear_agent(&safe);
    let mut s = settings();
    if s.active == safe {
        s.active.clear();
        save_settings(&s)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- 导出 / 导入（zip）

pub fn export_entries() -> Result<Vec<(String, Vec<u8>)>, String> {
    let s = settings();
    // 导出不含明文密钥：清空后写入。
    let mut sanitized = normalize_settings(s);
    for p in sanitized.providers.iter_mut() {
        p.api_key.clear();
    }
    let manifest = serde_json::json!({
        "format": "sparky-export",
        "version": 1,
        "app": "Sparky Learn Anything",
        "exported_at": chrono::Utc::now().to_rfc3339(),
        "keys_included": false,
    });
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    entries.push((
        "manifest.json".into(),
        serde_json::to_string_pretty(&manifest).unwrap().into_bytes(),
    ));
    entries.push((
        "settings.json".into(),
        serde_json::to_string_pretty(&sanitized).unwrap().into_bytes(),
    ));
    if let Some(u) = read_json_value(&root().join("usage.json")) {
        entries.push(("usage.json".into(), serde_json::to_string_pretty(&u).unwrap().into_bytes()));
    }
    let dir = logs_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
            .collect();
        files.sort();
        for p in files {
            if let Some(name) = p.file_name().and_then(|x| x.to_str()) {
                if let Ok(bytes) = std::fs::read(&p) {
                    entries.push((format!("logs/{}", name), bytes));
                }
            }
        }
    }
    // 阶段复盘报告：logs/reviews/<方向>.md 一并导出（每轮日志原样保留）。
    let rdir = reports_dir();
    if let Ok(rd) = std::fs::read_dir(&rdir) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
            .collect();
        files.sort();
        for p in files {
            if let Some(name) = p.file_name().and_then(|x| x.to_str()) {
                if let Ok(bytes) = std::fs::read(&p) {
                    entries.push((format!("logs/reviews/{}", name), bytes));
                }
            }
        }
    }
    // D1 遗留修复：当前轮 pending 状态随 logs/ 一并导出（不含密钥）。
    let pdir = pending_dir();
    if let Ok(rd) = std::fs::read_dir(&pdir) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
            .collect();
        files.sort();
        for p in files {
            if let Some(name) = p.file_name().and_then(|x| x.to_str()) {
                if let Ok(bytes) = std::fs::read(&p) {
                    entries.push((format!("logs/pending/{}", name), bytes));
                }
            }
        }
    }
    // Phase I：Agent 模式产物（plans/session/pending/attempts/metrics；不含密钥）随 logs/ 导出。
    let adir = logs_dir().join("agent");
    fn walk_agent(dir: &Path, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.is_dir() {
                walk_agent(&p, base, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                let rel_s = rel.to_string_lossy().replace('\\', "/");
                if rel_s.ends_with(".json") || rel_s.ends_with(".jsonl") || rel_s.ends_with(".md") || rel_s.ends_with(".html") {
                    if let Ok(bytes) = std::fs::read(&p) {
                        out.push((format!("logs/agent/{}", rel_s), bytes));
                    }
                }
            }
        }
    }
    let mut agent_files: Vec<(String, Vec<u8>)> = Vec::new();
    if adir.exists() {
        walk_agent(&adir, &adir, &mut agent_files);
    }
    entries.extend(agent_files);
    Ok(entries)
}

pub struct ParsedImport {
    pub exported_at: String,
    pub settings_val: Option<serde_json::Value>,
    pub usage_val: Option<serde_json::Value>,
    pub logs: Vec<(String, Vec<u8>)>,
    pub reports: Vec<(String, Vec<u8>)>,
    pub pending: Vec<(String, Vec<u8>)>,
    pub agent: Vec<(String, Vec<u8>)>,
}

/// 校验并拆分导出包内容；预览与实际导入共用同一套规则。
pub fn parse_import_entries(entries: &[(String, Vec<u8>)]) -> Result<ParsedImport, String> {
    let mut manifest_ok = false;
    let mut exported_at = String::new();
    let mut settings_val: Option<serde_json::Value> = None;
    let mut usage_val: Option<serde_json::Value> = None;
    let mut logs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut reports: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pending: Vec<(String, Vec<u8>)> = Vec::new();
    let mut agent: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, bytes) in entries {
        let clean = name.replace('\\', "/");
        if clean.starts_with('/') || clean.contains("..") {
            return Err(format!("备份包内含非法路径：{}", name));
        }
        if clean == "manifest.json" {
            let v: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|_| "备份 manifest 损坏".to_string())?;
            if v.get("format").and_then(|x| x.as_str()) == Some("sparky-export") {
                manifest_ok = true;
                exported_at = v
                    .get("exported_at")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
            }
        } else if clean == "settings.json" {
            settings_val = serde_json::from_slice(bytes).ok();
        } else if clean == "usage.json" {
            usage_val = serde_json::from_slice(bytes).ok();
        } else if let Some(rest) = clean.strip_prefix("logs/") {
            if let Some(rname) = rest.strip_prefix("reviews/") {
                if rname.ends_with(".md") && !rname.contains('/') && !rname.is_empty() {
                    reports.push((rname.to_string(), bytes.clone()));
                }
            } else if let Some(pname) = rest.strip_prefix("pending/") {
                if pname.ends_with(".json") && !pname.contains('/') && !pname.is_empty() {
                    pending.push((pname.to_string(), bytes.clone()));
                }
            } else if let Some(aname) = rest.strip_prefix("agent/") {
                if !aname.is_empty()
                    && !aname.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..")
                    && (aname.ends_with(".json") || aname.ends_with(".jsonl") || aname.ends_with(".md") || aname.ends_with(".html"))
                {
                    agent.push((aname.to_string(), bytes.clone()));
                }
            } else if rest.ends_with(".md") && !rest.contains('/') && !rest.is_empty() {
                logs.push((rest.to_string(), bytes.clone()));
            }
        }
    }
    if !manifest_ok {
        return Err("不是有效的 Sparky 导出包（缺少 manifest）".into());
    }
    let _ = manifest_ok;
    Ok(ParsedImport {
        exported_at,
        settings_val,
        usage_val,
        logs,
        reports,
        pending,
        agent,
    })
}

#[derive(Clone, Debug, Default)]
pub struct ImportPreviewData {
    pub exported_at: String,
    pub directions: Vec<String>,
    pub round_count: usize,
    pub report_count: usize,
    pub pending_count: usize,
    pub replace_directions: Vec<String>,
    pub new_directions: Vec<String>,
}

fn imported_direction_names(parsed: &ParsedImport) -> Vec<String> {
    let mut names: Vec<String> = parsed
        .logs
        .iter()
        .filter_map(|(fname, _)| fname.strip_suffix(".md").map(|x| x.to_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn preview_import_entries(entries: &[(String, Vec<u8>)]) -> Result<ImportPreviewData, String> {
    let parsed = parse_import_entries(entries)?;
    let directions = imported_direction_names(&parsed);
    let round_count = parsed
        .logs
        .iter()
        .map(|(_, bytes)| {
            let text = String::from_utf8_lossy(bytes);
            parse_log_text(&text).rounds.len()
        })
        .sum();
    let existing: Vec<String> = list_directions().into_iter().map(|d| d.name).collect();
    let mut replace_directions: Vec<String> = directions
        .iter()
        .filter(|n| existing.iter().any(|e| e == *n))
        .cloned()
        .collect();
    let mut new_directions: Vec<String> = directions
        .iter()
        .filter(|n| !existing.iter().any(|e| e == *n))
        .cloned()
        .collect();
    replace_directions.sort();
    new_directions.sort();
    Ok(ImportPreviewData {
        exported_at: parsed.exported_at,
        directions,
        round_count,
        report_count: parsed.reports.len(),
        pending_count: parsed.pending.len(),
        replace_directions,
        new_directions,
    })
}

/// 导入覆盖前把当前日志/设置/复盘/pending 打包备份到 `config/backups/`（不含密钥）。
fn create_import_backup() -> Result<PathBuf, String> {
    let entries = export_entries()?;
    let bytes = crate::zipmini::write_zip(&entries)?;
    let dir = root().join("backups");
    std::fs::create_dir_all(&dir).map_err(|e| format!("建备份目录失败：{}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut n = 0u32;
    let path = loop {
        let name = if n == 0 {
            format!("sparky-import-backup-{}.zip", stamp)
        } else {
            format!("sparky-import-backup-{}-{}.zip", stamp, n)
        };
        let p = dir.join(name);
        if !p.exists() {
            break p;
        }
        n += 1;
    };
    atomic_write(&path, &bytes).map_err(|e| format!("写导入前备份失败：{}", e))?;
    Ok(path)
}

#[derive(Clone, Debug, Default)]
pub struct ImportOutcome {
    pub backup_path: String,
    pub direction_count: usize,
    pub round_count: usize,
    pub report_count: usize,
    pub replaced_directions: Vec<String>,
    pub added_directions: Vec<String>,
}

pub fn import_entries(entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    import_entries_with_outcome(entries).map(|_| ())
}

pub fn import_entries_with_outcome(entries: &[(String, Vec<u8>)]) -> Result<ImportOutcome, String> {
    let parsed = parse_import_entries(entries)?;
    let preview = preview_import_entries(entries)?;
    // 先做安全备份，再覆盖本地日志；取消/校验失败不会走到这里。
    let backup = create_import_backup()?;
    let dir = logs_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建日志目录失败：{}", e))?;
    // 导入覆盖日志目录：移除现有 md 与备份，再写入包内方向。
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if name.ends_with(".md") || name.ends_with(".md.bak") {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    for (fname, bytes) in &parsed.logs {
        let path = dir.join(fname);
        atomic_write(&path, bytes).map_err(|e| format!("导入日志失败：{}", e))?;
    }
    // 导入覆盖报告目录：先把现有报告与备份清掉，再写入包内报告（旧包没有报告时自然为空）。
    let rdir = reports_dir();
    let _ = std::fs::create_dir_all(&rdir);
    if let Ok(rd) = std::fs::read_dir(&rdir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if name.ends_with(".md") || name.ends_with(".md.bak") || name.contains(".tmp") {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    for (fname, bytes) in &parsed.reports {
        let path = rdir.join(fname);
        atomic_write(&path, bytes).map_err(|e| format!("导入阶段复盘失败：{}", e))?;
    }
    // 导入覆盖 pending 目录：旧 pending 不残留；包内 pending 原样恢复。
    clear_all_pending();
    if !parsed.pending.is_empty() {
        let pdir = pending_dir();
        let _ = std::fs::create_dir_all(&pdir);
        for (fname, bytes) in &parsed.pending {
            let path = pdir.join(fname);
            atomic_write(&path, bytes).map_err(|e| format!("导入 pending 失败：{}", e))?;
        }
    }
    // Phase I：导入覆盖 agent 目录（旧包没有 agent 文件则清空，不残留旧会话）。
    let adir = logs_dir().join("agent");
    if adir.exists() {
        let _ = std::fs::remove_dir_all(&adir);
    }
    if !parsed.agent.is_empty() {
        for (aname, bytes) in &parsed.agent {
            let path = adir.join(aname);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            atomic_write(&path, bytes).map_err(|e| format!("导入 agent 数据失败：{}", e))?;
        }
    }
    let mut imported_settings: Option<Settings> = None;
    if let Some(v) = parsed.settings_val {
        let (mut s, _) = parse_settings_value(&v);
        // 导出包里的 settings 密钥已被脱敏（永远为空）；导入时不能因此悄悄抹掉
        // 本机已保存的密钥：同 id 且同 base_url（或同 base_url + 同模型）的 provider 沿用本地密钥。
        // 仅同源（base_url 完全一致）才沿用，避免把本地密钥带到另一个服务地址。
        let current = settings();
        for p in s.providers.iter_mut() {
            p.api_key.clear();
            let base_norm = p.base_url.trim().trim_end_matches('/').to_ascii_lowercase();
            let found = current.providers.iter().find(|c| {
                let cbase = c.base_url.trim().trim_end_matches('/').to_ascii_lowercase();
                !c.api_key.trim().is_empty()
                    && cbase == base_norm
                    && (c.id == p.id || c.model.trim() == p.model.trim())
            });
            if let Some(c) = found {
                p.api_key = c.api_key.clone();
            }
        }
        // 导入的 current 方向必须真实存在，否则清空。
        if !s.active.is_empty() && !log_path(&s.active).map(|p| p.exists()).unwrap_or(false) {
            s.active.clear();
        }
        s.onboarding_done = true;
        imported_settings = Some(s);
    }
    if let Some(s) = imported_settings {
        save_settings(&s)?;
    }
    if let Some(u) = parsed.usage_val {
        let body = serde_json::to_string_pretty(&u).map_err(|e| e.to_string())?;
        atomic_write(&root().join("usage.json"), body.as_bytes())
            .map_err(|e| format!("导入用量失败：{}", e))?;
    }
    Ok(ImportOutcome {
        backup_path: backup.to_string_lossy().to_string(),
        direction_count: preview.directions.len(),
        round_count: preview.round_count,
        report_count: preview.report_count,
        replaced_directions: preview.replace_directions,
        added_directions: preview.new_directions,
    })
}

mod tests {
    use super::*;

    #[test]
    fn kernel_completes_a_round() {
        let (_g, d) = test_root("kernel");
        let _ = d;

        let map = vec![
            "写出这个方向里你能说清的 5 个词，标出最说不清的那个".to_string(),
            "找一件这个方向的真实作品或案例，写它好在哪、差在哪".to_string(),
            "就这个方向做一次最小的真实产出".to_string(),
        ];
        ensure_direction("围棋", "能跟朋友下完一盘不崩", &map).unwrap();
        let log = parse_log("围棋");
        assert_eq!(log.goal, "能跟朋友下完一盘不崩");
        assert_eq!(log.items.len(), 3);
        assert!(log.items.iter().all(|i| i.state == " "));

        let (idx, task) = next_item("围棋").unwrap();
        assert_eq!((idx, task.as_str()), (0, map[0].as_str()));
        mark_item("围棋", idx, true);
        append_round("围棋", &task, "C3", "这一手对了，但没算到气").unwrap();

        let after = parse_log("围棋");
        assert_eq!(after.items[0].state, "x");
        assert_eq!(after.items[1].state, " ");
        assert_eq!(after.last_note, "这一手对了，但没算到气");
        assert_eq!(next_item("围棋").unwrap().0, 1);
        assert_eq!(after.rounds.len(), 1);

        let g = list_directions().into_iter().find(|x| x.name == "围棋").unwrap();
        assert_eq!((g.done, g.total), (1, 3));
        set_current("围棋");
        assert_eq!(current_direction(), "围棋");

        add_usage(120);
        assert_eq!((usage().total_tokens, usage().calls), (120, 1));
    }

    #[test]
    fn offline_fallback_still_gives_a_round() {
        let (_g, _d) = test_root("offline-fallback-round");
        let p = ProviderConfig {
            id: "t".into(),
            name: "test".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: "test".into(),
            quality_model: "test".into(),
            api_key: String::new(),
        };
        let c =
            tauri::async_runtime::block_on(crate::llm::clarify("想学围棋", &p)).unwrap();
        assert!(!c.clarify.map.is_empty() && !c.clarify.goal.is_empty() && !c.clarify.reply.is_empty());
        assert!(c.degraded);
        let r = tauri::async_runtime::block_on(
            crate::llm::make_round(&c.clarify.goal, &c.clarify.map[0], "", &p),
        )
        .unwrap();
        assert!(!r.spec.task.is_empty());
        assert_eq!(r.spec.doc["schema_version"], "artboard-1");
        assert_eq!(r.spec.doc["interaction"]["type"], "text");
        assert!(r.spec.doc.get("scene").is_none());
        assert!(crate::artboard::validate_doc(&r.spec.doc).is_empty());
        assert!(r.degraded());
        let j = tauri::async_runtime::block_on(
            crate::llm::judge(&c.clarify.goal, &r.spec.task, "C3", "", &p, None),
        );
        assert!(j.is_err());
    }

    #[test]
    fn atomic_write_keeps_previous_backup_and_never_truncates() {
        let (_g, d) = test_root("atomic");
        let p = d.join("state.json");
        atomic_write(&p, b"v1").unwrap();
        atomic_write(&p, b"v2-longer-content").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v2-longer-content");
        assert_eq!(std::fs::read_to_string(backup_path(&p)).unwrap(), "v1");

        // 模拟中断：主文件丢失，只剩 .bak -> 从 .bak 恢复。
        std::fs::remove_file(&p).unwrap();
        let recovered = read_text_recover(&p, |t| !t.is_empty()).unwrap();
        assert_eq!(recovered, "v1");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v1");
    }

    #[test]
    fn corrupt_primary_falls_back_to_bak_for_settings_and_logs() {
        let (_g, d) = test_root("corrupt");
        // settings: 先保存 v1，再保存 v2，然后把手改坏主文件。
        upsert_provider(None, "A", "https://api.deepseek.com", "m1", "q1", Some("sk-1"), false, true).unwrap();
        upsert_provider(None, "B", "http://127.0.0.1:11434/v1", "m2", "q2", None, false, false).unwrap();
        let p = d.join("settings.json");
        std::fs::write(&p, b"{not-json").unwrap();
        let s = settings();
        assert_eq!(s.providers.len(), 1, "应回退到 .bak 中的上一版");
        assert_eq!(s.providers[0].name, "A");
        assert!(valid_json_text(&std::fs::read_to_string(&p).unwrap()));

        // log: 写完一轮后写坏主文件，解析应回退 .bak。
        ensure_direction("围棋", "目标", &["一".into(), "二".into()]).unwrap();
        let logp = log_path("围棋").unwrap();
        // 再写一次让它产生 .bak
        replace_map("围棋", &["一".into(), "二改".into(), "三".into()]).unwrap();
        std::fs::write(&logp, b"\xff\xfe broken").unwrap();
        let log = parse_log("围棋");
        assert_eq!(log.items.len(), 2);
    }

    #[test]
    fn legacy_single_settings_migrates_without_losing_data() {
        let (_g, d) = test_root("migrate");
        let legacy = serde_json::json!({
            "api_key": "sk-old",
            "base_url": "https://example.com/v1",
            "model": "my-model",
            "quality_model": "my-quality",
            "active": "围棋"
        });
        std::fs::write(d.join("settings.json"), serde_json::to_string(&legacy).unwrap()).unwrap();
        let s = settings();
        assert_eq!(s.providers.len(), 1);
        let p = &s.providers[0];
        assert_eq!(p.api_key, "sk-old");
        assert_eq!(p.base_url, "https://example.com/v1");
        assert_eq!(p.model, "my-model");
        assert_eq!(p.quality_model, "my-quality");
        assert_eq!(s.active, "围棋");
        assert_eq!(s.active_provider_id, p.id);
        // 已回写成新 schema
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(d.join("settings.json")).unwrap()).unwrap();
        assert!(v.get("providers").is_some());
        assert_eq!(v.get("active").and_then(|x| x.as_str()), Some("围棋"));
    }

    #[test]
    fn legacy_openai_default_migrates_to_deepseek() {
        let (_g, d) = test_root("migrate-openai");
        let legacy = serde_json::json!({
            "api_key": "",
            "base_url": "https://api.openai.com/v1",
            "model": "gpt-4o-mini",
            "quality_model": "gpt-4o-mini",
            "active": ""
        });
        std::fs::write(d.join("settings.json"), serde_json::to_string(&legacy).unwrap()).unwrap();
        let s = settings();
        assert_eq!(s.providers[0].base_url, DEFAULT_BASE_URL);
        assert_eq!(s.providers[0].model, DEFAULT_MODEL);
    }

    #[test]
    fn providers_crud_and_clear_key_and_offline() {
        let (_g, _d) = test_root("providers");
        let s = upsert_provider(None, "DeepSeek", "https://api.deepseek.com", "deepseek-flash", "deepseek-flash", Some("sk-a"), false, true).unwrap();
        assert!(s.online());
        let id_a = s.active_provider_id.clone();
        let s = upsert_provider(None, "Local", "http://127.0.0.1:11434/v1", "llama3", "", Some("ollama"), false, false).unwrap();
        assert_eq!(s.providers.len(), 2);
        let id_b = s.providers[1].id.clone();
        assert_eq!(s.active_provider_id, id_a);
        let s = set_active_provider(&id_b).unwrap();
        assert_eq!(s.active_provider_id, id_b);
        assert!(s.online());
        let s = set_active_provider(&id_a).unwrap();
        assert!(s.online());
        // 编辑留空 api_key 保留旧密钥
        let s = upsert_provider(Some(&id_a), "DeepSeek", "https://api.deepseek.com", "deepseek-flash", "deepseek-flash", Some(""), false, false).unwrap();
        assert_eq!(s.providers[0].api_key, "sk-a");
        // 显式清除密钥
        let s = clear_provider_key(&id_a).unwrap();
        assert_eq!(s.providers[0].api_key, "");
        assert!(!s.online());
        // 删除 active 后切到剩余
        let s = delete_provider(&id_a).unwrap();
        assert_eq!(s.providers.len(), 1);
        assert_eq!(s.active_provider_id, id_b);
    }

    #[test]
    fn direction_management_rename_delete_skip_restore_redraw() {
        let (_g, _d) = test_root("dirs");
        let map: Vec<String> = (0..12).map(|i| format!("任务 {}", i)).collect();
        for i in 0..10 {
            ensure_direction(&format!("方向{}", i), "目标", &map[..3]).unwrap();
        }
        assert_eq!(list_directions().len(), 10);
        set_current("方向0");
        rename_direction("方向0", "新名字").unwrap();
        assert_eq!(current_direction(), "新名字");
        assert!(list_directions().iter().any(|d| d.name == "新名字"));
        assert!(!list_directions().iter().any(|d| d.name == "方向0"));

        // skip / restore
        set_item_state("新名字", 1, "s").unwrap();
        assert_eq!(parse_log("新名字").items[1].state, "s");
        // next_item 跳过 skipped 项
        assert_eq!(next_item("新名字").unwrap().0, 0);
        mark_item("新名字", 0, true);
        assert_eq!(next_item("新名字").unwrap().0, 2);
        set_item_state("新名字", 1, " ").unwrap();
        assert_eq!(parse_log("新名字").items[1].state, " ");

        replace_map("新名字", &["甲".into(), "乙".into()]).unwrap();
        let log = parse_log("新名字");
        assert_eq!(log.items.len(), 2);
        assert_eq!(log.goal, "目标");

        delete_direction("新名字").unwrap();
        assert_eq!(current_direction(), "");
        assert_eq!(list_directions().len(), 9);
    }

    #[test]
    fn full_round_history_and_verifier_metadata_parse() {
        let (_g, _d) = test_root("history");
        ensure_direction("历史", "g", &["t".into()]).unwrap();
        for i in 0..6 {
            append_round_meta(
                "历史",
                "题",
                &format!("答{}", i),
                &format!("点评{}", i),
                "过（本地判定 board-v1）",
                "board-v1",
            )
            .unwrap();
        }
        let log = parse_log("历史");
        assert_eq!(log.rounds.len(), 6);
        assert_eq!(log.rounds[5].did, "答5");
        assert_eq!(log.rounds[5].verifier, "board-v1");
        assert!(log.rounds[5].verdict.contains("过"));
        // 旧日志没有判定行也能读
        let p = log_path("旧").unwrap();
        atomic_write(&p, "# forge - 旧\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评\n".as_bytes()).unwrap();
        let old = parse_log("旧");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.items.len(), 1);
        assert_eq!(old.rounds[0].verdict, "");
    }

    #[test]
    fn hint_and_review_lines_parse_and_old_logs_stay_readable() {
        let (_g, _d) = test_root("hint-review-log");
        ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        let hints = vec![
            RoundHint {
                level: 1,
                text: "先数一数这块棋的气".into(),
                source: "model".into(),
            },
            RoundHint {
                level: 2,
                text: "看最紧的那一边".into(),
                source: "offline".into(),
            },
        ];
        append_round_with_hints(
            "围棋",
            "数气",
            "C3",
            "漏了一路气",
            "再练（本地判定 board-v1）",
            "board-v1",
            &hints,
        )
        .unwrap();
        let log = parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        assert_eq!(log.rounds[0].hint_count, 2);
        assert_eq!(log.rounds[0].hints.len(), 2);
        assert_eq!(log.rounds[0].hints[0].level, 1);
        assert_eq!(log.rounds[0].hints[0].source, "model");
        assert_eq!(log.rounds[0].hints[1].source, "offline");
        assert_eq!(log.rounds[0].review, "");

        append_round_review("围棋", "离线复盘（未调用模型）：参考坐标：C3。").unwrap();
        let log2 = parse_log("围棋");
        assert!(log2.rounds[0].review.contains("离线复盘（未调用模型）"));
        assert!(log2.rounds[0].review.contains("参考坐标：C3"));
        // 重复写复盘只替换同一行，不重复追加。
        append_round_review("围棋", "离线复盘（未调用模型）：更新后的参考要点。").unwrap();
        let text = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert_eq!(text.matches("- 复盘：").count(), 1);

        // 新一轮写入“提示：无”，且不会串到上一轮的复盘。
        append_round_meta("围棋", "第二题", "D4", "第二评", "过", "board-v1").unwrap();
        let log3 = parse_log("围棋");
        assert_eq!(log3.rounds.len(), 2);
        assert_eq!(log3.rounds[0].hint_count, 2);
        assert!(log3.rounds[0].review.contains("更新后的参考要点"));
        assert_eq!(log3.rounds[1].hint_count, 0);
        assert!(log3.rounds[1].hints.is_empty());
        assert_eq!(log3.rounds[1].review, "");
        append_round_review("围棋", "第二题复盘").unwrap();
        let log4 = parse_log("围棋");
        assert!(log4.rounds[0].review.contains("更新后的参考要点"));
        assert_eq!(log4.rounds[1].review, "第二题复盘");

        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("- 提示：2 级"), "{}", raw);
        assert!(raw.contains("- 提示 1：先数一数这块棋的气"), "{}", raw);
        assert!(raw.contains("- 提示 2（离线）：看最紧的那一边"), "{}", raw);
        assert!(raw.contains("- 提示：无"), "{}", raw);
        assert!(raw.contains("- 复盘：第二题复盘"), "{}", raw);

        // 旧日志（没有提示/复盘行）仍可完整解析。
        let p = log_path("旧2").unwrap();
        atomic_write(
            &p,
            "# forge - 旧2\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评\n".as_bytes(),
        )
        .unwrap();
        let old = parse_log("旧2");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.rounds[0].did, "旧答");
        assert_eq!(old.rounds[0].hint_count, 0);
        assert!(old.rounds[0].hints.is_empty());
        assert_eq!(old.rounds[0].review, "");
    }

    #[test]
    fn trace_fields_and_rotation() {
        let (_g, d) = test_root("trace");
        let ev = TraceEvent::new("judge", "ok", 42, "")
            .duration(123)
            .model("deepseek-flash")
            .prompt("judge-v1")
            .verifier("board-v1");
        trace_record(&ev, 100_000);
        let ev2 = TraceEvent::new("clarify", "cancelled", 0, "已取消").duration(9);
        trace_record(&ev2, 100_000);
        let text = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let lines: Vec<serde_json::Value> = text.trim().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["stage"], "judge");
        assert_eq!(lines[0]["duration_ms"], 123);
        assert_eq!(lines[0]["tokens"], 42);
        assert_eq!(lines[0]["model"], "deepseek-flash");
        assert_eq!(lines[0]["prompt_version"], "judge-v1");
        assert_eq!(lines[0]["result"], "ok");
        assert_eq!(lines[0]["verifier"], "board-v1");
        assert_eq!(lines[0]["error"], "");
        assert_eq!(lines[1]["result"], "cancelled");
        assert_eq!(lines[1]["error"], "已取消");

        // 小上限触发轮转：最多保留 .1 / .2
        for i in 0..12 {
            let e = TraceEvent::new("ping", "ok", 0, "").note(&format!("n{}", i));
            trace_record(&e, 80);
        }
        assert!(d.join("trace.jsonl.1").exists());
        assert!(d.join("trace.jsonl.2").exists());
        assert!(std::fs::metadata(d.join("trace.jsonl")).unwrap().len() < 300);
    }

    #[test]
    fn export_import_roundtrip_redacts_keys_and_preserves_state() {
        let (_g, d_a) = test_root("export-src");
        ensure_direction("围棋", "下完一盘", &["数气".into(), "落子".into(), "复盘".into()]).unwrap();
        ensure_direction("吉他", "弹一首歌", &["和弦".into(), "节奏".into()]).unwrap();
        mark_item("吉他", 0, true);
        append_round_meta("吉他", "节奏", "C3", "点评", "过（本地判定 board-v1）", "board-v1").unwrap();
        upsert_provider(None, "DeepSeek", "https://api.deepseek.com", "deepseek-flash", "deepseek-flash", Some("sk-secret-key"), false, true).unwrap();
        set_current("吉他");
        let entries = export_entries().unwrap();
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        // 明文密钥绝不能进 zip
        assert!(!bytes.windows(b"sk-secret-key".len()).any(|w| w == b"sk-secret-key"));
        let zp = d_a.join("out.zip");
        std::fs::write(&zp, &bytes).unwrap();

        // 新环境导入（沿用同一把测试锁，只切换 root）
        let d_b = set_root_for_test("export-dst");
        let _ = d_b;
        let parsed = crate::zipmini::read_zip(&bytes).unwrap();
        import_entries(&parsed).unwrap();
        let dirs = list_directions();
        assert_eq!(dirs.len(), 2);
        let g = parse_log("吉他");
        assert_eq!(g.goal, "弹一首歌");
        assert_eq!(g.items[0].state, "x");
        assert_eq!(g.rounds.len(), 1);
        assert_eq!(g.rounds[0].verifier, "board-v1");
        assert_eq!(current_direction(), "吉他");
        let s = settings();
        assert_eq!(s.providers.len(), 1);
        assert_eq!(s.providers[0].api_key, "", "导入后密钥必须为空");
        assert_eq!(s.active_provider_id, s.providers[0].id);
    }

    #[test]
    fn import_preserves_local_keys_only_for_same_endpoint() {
        let (_g, d) = test_root("import-key-preserve");
        ensure_direction("围棋", "下一盘棋", &["数气".into()]).unwrap();
        upsert_provider(
            None,
            "DeepSeek",
            "https://api.deepseek.com",
            "deepseek-flash",
            "deepseek-flash",
            Some("sk-local-key"),
            false,
            true,
        )
        .unwrap();
        let entries = export_entries().unwrap();
        // 导出包本身仍然不含密钥。
        let zip = crate::zipmini::write_zip(&entries).unwrap();
        assert!(!String::from_utf8_lossy(&zip).contains("sk-local-key"));

        // 同环境导入（同 id + 同 base_url）：本地密钥保留，仍是可用在线状态。
        import_entries(&entries).unwrap();
        let s = settings();
        assert_eq!(s.providers.len(), 1);
        assert_eq!(s.providers[0].api_key, "sk-local-key");
        assert!(s.online());

        // 同 base_url 但换了 provider id（同模型）也能保留。
        let mut entries2 = entries.clone();
        for (name, bytes) in entries2.iter_mut() {
            if name == "settings.json" {
                let mut v: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                v["providers"][0]["id"] = serde_json::json!("renamed-provider");
                *bytes = serde_json::to_vec(&v).unwrap();
            }
        }
        import_entries(&entries2).unwrap();
        let s2 = settings();
        assert_eq!(s2.providers[0].id, "renamed-provider");
        assert_eq!(s2.providers[0].api_key, "sk-local-key");

        // 不同 base_url 的导入配置不会带走本地密钥。
        let mut entries3 = entries.clone();
        for (name, bytes) in entries3.iter_mut() {
            if name == "settings.json" {
                let mut v: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                v["providers"][0]["base_url"] = serde_json::json!("https://other.example.com");
                *bytes = serde_json::to_vec(&v).unwrap();
            }
        }
        import_entries(&entries3).unwrap();
        let s3 = settings();
        assert_eq!(s3.providers.len(), 1);
        assert_eq!(s3.providers[0].api_key, "");
        assert!(!s3.online());
        let _ = d;
    }

    #[test]
    fn attribution_lines_parse_and_old_logs_stay_readable() {
        let (_g, _d) = test_root("attr-lines");
        ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        let a1 = RoundAttribution {
            status: "structured".into(),
            error_point: "漏了右边一路".into(),
            misconception: "[漏看气]".into(),
            next_focus: "先按四方向逐点数气".into(),
        };
        append_round_with_context("围棋", "数气", "3 口", "漏了右边", "再练", "board-v1", &[], Some(&a1)).unwrap();
        let a2 = RoundAttribution {
            status: "structured".into(),
            error_point: String::new(),
            misconception: "无".into(),
            next_focus: "保持逐项数气".into(),
        };
        append_round_with_context("围棋", "再数气", "4 口", "这次对了", "过", "board-v1", &[], Some(&a2)).unwrap();
        let a3 = RoundAttribution { status: "unavailable".into(), ..Default::default() };
        append_round_with_context("围棋", "旧格式", "答", "纯文本点评", "再练", "llm-v1", &[], Some(&a3)).unwrap();
        let a4 = RoundAttribution { status: "offline".into(), ..Default::default() };
        append_round_with_context("围棋", "离线题", "答", "离线点评", "离线自评", "offline-self", &[], Some(&a4)).unwrap();

        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("- 归因：结构化"), "{}", raw);
        assert!(raw.contains("- 错因：[漏看气] 漏了右边一路"), "{}", raw);
        assert!(raw.contains("- 下一步：先按四方向逐点数气"), "{}", raw);
        assert!(raw.contains("- 归因：未结构化"), "{}", raw);
        assert!(raw.contains("- 归因：离线未归因"), "{}", raw);
        // pass 且无误解不写错因行，跳过空标签。
        assert_eq!(raw.matches("- 错因：").count(), 1, "{}", raw);

        let log = parse_log("围棋");
        assert_eq!(log.rounds.len(), 4);
        assert_eq!(log.rounds[0].attribution, "structured");
        assert_eq!(log.rounds[0].misconception, "漏看气");
        assert_eq!(log.rounds[0].error_point, "漏了右边一路");
        assert_eq!(log.rounds[0].next_focus, "先按四方向逐点数气");
        assert_eq!(log.rounds[1].attribution, "structured");
        assert_eq!(log.rounds[1].misconception, "");
        assert_eq!(log.rounds[1].next_focus, "保持逐项数气");
        assert_eq!(log.rounds[2].attribution, "unavailable");
        assert_eq!(log.rounds[3].attribution, "offline");

        // 旧日志没有归因/错因行仍完整可读。
        let p = log_path("旧归因").unwrap();
        atomic_write(
            &p,
            "# forge - 旧归因\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评\n".as_bytes(),
        )
        .unwrap();
        let old = parse_log("旧归因");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.rounds[0].feedback, "旧评");
        assert_eq!(old.rounds[0].attribution, "");
        assert!(old.rounds[0].misconception.is_empty());
        assert!(notebook_entries("旧归因").is_empty());
    }

    fn append_attr(dir: &str, n: usize, tag: &str, ep: &str) {
        let a = RoundAttribution {
            status: "structured".into(),
            error_point: ep.into(),
            misconception: tag.into(),
            next_focus: format!("下一步{}", n),
        };
        append_round_with_context(
            dir,
            &format!("题{}", n),
            "答",
            &format!("点评{}", n),
            "再练",
            "llm-v1",
            &[],
            Some(&a),
        )
        .unwrap();
    }

    #[test]
    fn notebook_aggregates_sorts_edits_removes_and_export_import_roundtrip() {
        let (_g, _d) = test_root("notebook-src");
        ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        append_attr("围棋", 1, "漏看气", "把第 2 行气数成 3 口");
        append_attr("围棋", 2, "坐标顺序", "把行列写反了");
        append_attr("围棋", 3, "漏看气", "漏数右边一路");
        append_attr("围棋", 4, "忽略边界", "边界少看一行");
        append_attr("围棋", 5, "漏看气", "漏数右边一路");
        // pass 无误解 + 未结构化不进入错因本。
        let pass = RoundAttribution {
            status: "structured".into(),
            error_point: String::new(),
            misconception: "".into(),
            next_focus: "继续保持".into(),
        };
        append_round_with_context("围棋", "通过题", "对", "对了", "过", "board-v1", &[], Some(&pass)).unwrap();
        let un = RoundAttribution { status: "unavailable".into(), ..Default::default() };
        append_round_with_context("围棋", "旧格式", "答", "纯文本", "再练", "llm-v1", &[], Some(&un)).unwrap();

        let nb = notebook_entries("围棋");
        assert_eq!(nb.len(), 3);
        assert_eq!((nb[0].tag.as_str(), nb[0].count), ("漏看气", 3));
        assert_eq!((nb[1].tag.as_str(), nb[1].count), ("坐标顺序", 1));
        assert_eq!(nb[2].tag, "忽略边界");
        assert_eq!(nb[0].last_error_point, "漏数右边一路");
        assert_eq!(nb[0].error_points[0], "漏数右边一路");
        assert!(nb[0].error_points.contains(&"把第 2 行气数成 3 口".to_string()));
        assert_eq!(nb[0].error_points.len(), 2);
        let points = current_error_points("围棋");
        assert_eq!(points.len(), 5);
        assert_eq!(points[0].error_point, "漏数右边一路");

        // 改名/合并：旧日志标签不变，错因本聚合合并计数。
        rename_misconception("围棋", "漏看气", "边界漏看").unwrap();
        rename_misconception("围棋", "坐标顺序", "边界漏看").unwrap();
        let nb2 = notebook_entries("围棋");
        assert_eq!(nb2.len(), 2);
        assert_eq!((nb2[0].tag.as_str(), nb2[0].count), ("边界漏看", 4));
        // 移除标签：错因本与当前错点不再展示，但轮次日志保留原标签。
        remove_misconception("围棋", "忽略边界").unwrap();
        let nb3 = notebook_entries("围棋");
        assert_eq!(nb3.len(), 1);
        assert_eq!(nb3[0].tag, "边界漏看");
        assert_eq!(nb3[0].count, 4);
        assert!(current_error_points("围棋").iter().all(|p| p.error_point != "边界少看一行"));
        let log = parse_log("围棋");
        assert_eq!(log.rounds.len(), 7);
        assert_eq!(log.rounds[0].misconception, "漏看气");
        assert_eq!(log.rounds[3].misconception, "忽略边界");
        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("## 错因本"), "{}", raw);
        assert!(raw.contains("- 合并：[漏看气] => [边界漏看]"), "{}", raw);
        assert!(raw.contains("- 移除：[忽略边界]"), "{}", raw);
        // 错因本段在末尾时，新轮次插在它前面，复盘仍写入正确轮次。
        append_attr("围棋", 6, "边界漏看", "又一次看不到边界");
        append_round_review("围棋", "复盘保留").unwrap();
        let log2 = parse_log("围棋");
        assert_eq!(log2.rounds.len(), 8);
        assert_eq!(log2.rounds[7].review, "复盘保留");
        assert_eq!(log2.rounds[7].misconception, "边界漏看");
        assert!(std::fs::read_to_string(log_path("围棋").unwrap())
            .unwrap()
            .contains("## 错因本"));
        assert_eq!(notebook_entries("围棋")[0].count, 5);

        // 导出/导入携带错因本覆盖（在 md 内）与轮次日志。
        let entries = export_entries().unwrap();
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let _d_b = set_root_for_test("notebook-dst");
        let parsed = crate::zipmini::read_zip(&bytes).unwrap();
        import_entries(&parsed).unwrap();
        let nb_imported = notebook_entries("围棋");
        assert_eq!(nb_imported.len(), 1);
        assert_eq!((nb_imported[0].tag.as_str(), nb_imported[0].count), ("边界漏看", 5));
        assert!(parse_log("围棋").rounds.iter().any(|r| r.misconception == "忽略边界"));
        assert!(parse_notebook_overrides("围棋").removed.contains(&"忽略边界".to_string()));
    }

    #[test]
    fn misconception_feed_selection_order_cap_and_empty_cases() {
        let e = |tag: &str, count: u32, last: &str, ep: &str| NotebookEntry {
            tag: tag.into(),
            count,
            last_error_point: ep.into(),
            error_points: if ep.is_empty() { vec![] } else { vec![ep.into()] },
            last_seen: last.into(),
        };
        assert_eq!(build_misconception_feed(&[]), "");
        let feed = build_misconception_feed(&[
            e("低频", 1, "2026-12-01 10:00", "x"),
            e("高频", 5, "2026-12-01 09:00", "漏了右边一路"),
            e("并列较新", 2, "2026-12-02 10:00", "y"),
            e("并列较旧", 2, "2026-12-01 10:00", "z"),
            e("", 9, "2026-12-03 10:00", "z"),
        ]);
        let lines: Vec<&str> = feed.lines().collect();
        assert_eq!(lines.len(), 3, "最多 3 个标签: {}", feed);
        assert!(lines[0].contains("高频") && lines[0].contains("错 5 次") && lines[0].contains("漏了右边一路"));
        assert!(lines[1].contains("并列较新"));
        assert!(lines[2].contains("并列较旧"));
        assert!(!feed.contains("低频"));
        // 空标签被跳过（即使 count 很高）。
        assert!(!feed.contains("空标签"));
        assert!(feed.chars().count() <= FEED_FORWARD_MAX_CHARS);

        // 超长错误点/总长度封顶。
        let long = "很长的错点".repeat(30);
        let big = build_misconception_feed(&[e("标签一", 3, "2026-12-01", &long), e("标签二", 2, "2026-12-01", &long), e("标签三", 1, "2026-12-01", &long)]);
        assert!(big.chars().count() <= FEED_FORWARD_MAX_CHARS, "len={}", big.chars().count());
        assert!(big.contains("标签一"));

        // 空错因本方向不注入。
        let (_g, _d) = test_root("feed-empty");
        ensure_direction("无错因", "目标", &["题".into()]).unwrap();
        append_round_meta("无错因", "题", "答", "旧点评", "再练", "llm-v1").unwrap();
        assert_eq!(misconception_feed("无错因"), "");
    }

    #[test]
    fn local_endpoint_without_key_is_online_and_remote_requires_key() {
        let (_g, _d) = test_root("local-endpoint");
        assert!(is_local_base_url("http://localhost:11434/v1"));
        assert!(is_local_base_url("http://127.0.0.1:11434/v1"));
        assert!(is_local_base_url("http://127.0.0.2:8000/v1"));
        assert!(is_local_base_url("http://[::1]:11434/v1"));
        assert!(!is_local_base_url("https://api.deepseek.com"));
        assert!(!is_local_base_url("https://api.openai.com/v1"));

        let s = upsert_provider(
            None,
            "Local",
            "http://127.0.0.1:11434/v1",
            "qwen2.5:7b",
            "qwen2.5:7b",
            Some(""),
            false,
            true,
        )
        .unwrap();
        assert!(s.online(), "本地端点空 key 应视为在线");
        let p = s.active_provider().unwrap();
        assert!(p.is_local() && p.configured() && !p.has_key());

        // 旧占位密钥 ollama 仍工作。
        let s = upsert_provider(
            None,
            "LocalOld",
            "http://localhost:11434/v1",
            "qwen",
            "qwen",
            Some("ollama"),
            false,
            true,
        )
        .unwrap();
        assert!(s.online());
        assert_eq!(s.active_provider().unwrap().api_key, "ollama");

        // 远端空 key 仍是离线。
        let id = s.active_provider_id.clone();
        let s = upsert_provider(
            Some(&id),
            "Remote",
            "https://api.deepseek.com",
            "deepseek-flash",
            "deepseek-flash",
            Some(""),
            true,
            true,
        )
        .unwrap();
        assert!(!s.online(), "远端空 key 必须保持离线");
        assert!(!s.active_provider().unwrap().configured());
    }

    #[test]
    fn pending_round_persists_export_imports_and_clears_on_rename_delete() {
        let (_g, _d) = test_root("pending-src");
        ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        let pr = PendingRound {
            direction: "围棋".into(),
            item_index: 0,
            task: "数气".into(),
            look_html: "<p>看这里</p>".into(),
            control: serde_json::json!({"type":"text"}),
            doc: serde_json::Value::Null,
            look_degraded: false,
            task_degraded: false,
            degraded: false,
            error: String::new(),
            misconception_feed: "- 漏看气（错 1 次）".into(),
            round_kind: ROUND_KIND_RETRY.into(),
            variant: VARIANT_MODEL.into(),
            variant_note: String::new(),
            variant_prompt: "task-v4".into(),
            item_state: "·".into(),
            policy_version: "scaffold-v1".into(),
            hint_budget: 2,
            feedback_tier: "standard".into(),
            hints: vec![
                PendingHint {
                    level: 1,
                    text: "先数气".into(),
                    source: "model".into(),
                    offline: false,
                    leak_filtered: false,
                    degraded: false,
                    error: String::new(),
                },
                PendingHint {
                    level: 2,
                    text: "按四个方向数".into(),
                    source: "offline".into(),
                    offline: true,
                    leak_filtered: false,
                    degraded: true,
                    error: "未配置模型".into(),
                },
            ],
            submitted: true,
            judged: Some(PendingJudged {
                direction: "围棋".into(),
                goal: "能下完一盘".into(),
                task: "数气".into(),
                did: "3 口".into(),
                feedback: "漏了右边一路".into(),
                verdict: "再练（模型判定）".into(),
                passed: false,
                verifier: "llm-v1".into(),
                control: serde_json::json!({"type":"text"}),
                hint_count: 2,
            }),
            feedback: None,
            review: Some(PendingReview {
                text: "复盘：先按四方向数气。".into(),
                tokens: 12,
                source: "model".into(),
                offline: false,
                degraded: false,
                error: String::new(),
            }),
            updated_at: String::new(),
        };
        save_pending(&pr).unwrap();
        let loaded = load_pending("围棋").unwrap();
        assert_eq!(loaded.task, "数气");
        assert_eq!(loaded.hints.len(), 2);
        assert_eq!(loaded.hints[1].source, "offline");
        assert!(loaded.submitted);
        assert_eq!(loaded.judged.as_ref().unwrap().did, "3 口");
        assert_eq!(loaded.review.as_ref().unwrap().text, "复盘：先按四方向数气。");
        // pending 是独立文件，不污染每轮 md（尚无轮次记录）。
        assert_eq!(parse_log("围棋").rounds.len(), 0);

        let entries = export_entries().unwrap();
        assert!(entries.iter().any(|(n, _)| n == "logs/pending/围棋.json"));
        let bytes = crate::zipmini::write_zip(&entries).unwrap();

        let _d2 = set_root_for_test("pending-dst");
        ensure_direction("旧方向", "旧目标", &["旧题".into()]).unwrap();
        save_pending(&PendingRound {
            direction: "旧方向".into(),
            item_index: 0,
            task: "旧题".into(),
            ..Default::default()
        })
        .unwrap();
        let parsed = crate::zipmini::read_zip(&bytes).unwrap();
        import_entries(&parsed).unwrap();
        assert!(load_pending("旧方向").is_none(), "导入应清掉包外的旧 pending");
        let imported = load_pending("围棋").unwrap();
        assert_eq!(imported.hints.len(), 2);
        assert!(imported.submitted);
        assert_eq!(imported.round_kind, ROUND_KIND_RETRY);
        assert_eq!(imported.variant, VARIANT_MODEL);
        assert_eq!(imported.variant_prompt, "task-v4");
        assert_eq!(imported.review.unwrap().text, "复盘：先按四方向数气。");

        // 重命名清 pending（新/旧名都不残留）。
        rename_direction("围棋", "新围棋").unwrap();
        assert!(load_pending("新围棋").is_none());
        assert!(load_pending("围棋").is_none());
        // 删除清 pending。
        save_pending(&PendingRound {
            direction: "新围棋".into(),
            item_index: 0,
            task: "数气".into(),
            ..Default::default()
        })
        .unwrap();
        delete_direction("新围棋").unwrap();
        assert!(load_pending("新围棋").is_none());
    }

    #[test]
    fn removed_misconception_restores_with_merge_chain_intact() {
        let (_g, _d) = test_root("restore-tag");
        ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        append_attr("围棋", 1, "漏看气", "把第 2 行气数成 3 口");
        append_attr("围棋", 2, "漏看气", "漏数右边一路");
        append_attr("围棋", 3, "坐标顺序", "把行列写反了");
        rename_misconception("围棋", "漏看气", "边界漏看").unwrap();
        remove_misconception("围棋", "边界漏看").unwrap();
        let nb1 = notebook_entries("围棋");
        assert_eq!(nb1.len(), 1);
        assert_eq!(nb1[0].tag, "坐标顺序");
        assert_eq!(removed_misconceptions("围棋"), vec!["边界漏看".to_string()]);
        assert!(!misconception_feed("围棋").contains("边界漏看"));
        assert!(current_error_points("围棋").iter().all(|p| p.tag != "边界漏看"));
        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("- 移除：[边界漏看]"), "{}", raw);

        restore_misconception("围棋", "边界漏看").unwrap();
        let raw2 = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(!raw2.contains("- 移除：[边界漏看]"), "{}", raw2);
        assert!(raw2.contains("- 合并：[漏看气] => [边界漏看]"), "{}", raw2);
        let nb = notebook_entries("围棋");
        assert_eq!(nb.len(), 2);
        assert_eq!((nb[0].tag.as_str(), nb[0].count), ("边界漏看", 2));
        assert!(misconception_feed("围棋").contains("边界漏看"));
        let points = current_error_points("围棋");
        assert!(points.iter().any(|p| p.tag == "边界漏看"));
        // 轮次日志里的原始标签保持不动；重复恢复报错。
        assert!(parse_log("围棋").rounds.iter().any(|r| r.misconception == "漏看气"));
        assert!(restore_misconception("围棋", "边界漏看").is_err());
    }

    #[test]
    fn import_preview_and_backup_preserve_old_logs_and_redact_keys() {
        let (_g, _d) = test_root("import-safe");
        ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        append_round_meta("围棋", "数气", "3 口", "旧点评", "再练", "board-v1").unwrap();
        upsert_provider(
            None,
            "DeepSeek",
            "https://api.deepseek.com",
            "deepseek-flash",
            "deepseek-flash",
            Some("sk-import-secret"),
            false,
            true,
        )
        .unwrap();
        let entries = export_entries().unwrap();
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let files = crate::zipmini::read_zip(&bytes).unwrap();

        // 当前状态：有同名方向「围棋」+ 额外方向「吉他」。
        append_round_meta("围棋", "第二题", "D4", "第二评", "过", "board-v1").unwrap();
        ensure_direction("吉他", "弹一首歌", &["和弦".into()]).unwrap();
        append_round_meta("吉他", "和弦", "C", "吉他去留", "过", "llm-v1").unwrap();

        let preview = preview_import_entries(&files).unwrap();
        assert_eq!(preview.directions, vec!["围棋".to_string()]);
        assert_eq!(preview.round_count, 1);
        assert_eq!(preview.replace_directions, vec!["围棋".to_string()]);
        assert!(preview.new_directions.is_empty());

        let outcome = import_entries_with_outcome(&files).unwrap();
        assert_eq!(outcome.direction_count, 1);
        assert_eq!(outcome.round_count, 1);
        assert_eq!(outcome.replaced_directions, vec!["围棋".to_string()]);
        assert!(outcome.added_directions.is_empty());
        let backup_path = std::path::PathBuf::from(&outcome.backup_path);
        assert!(backup_path.exists(), "导入前必须生成备份: {}", outcome.backup_path);
        let backup_bytes = std::fs::read(&backup_path).unwrap();
        assert!(
            !backup_bytes
                .windows(b"sk-import-secret".len())
                .any(|w| w == b"sk-import-secret"),
            "备份也不得包含明文密钥"
        );
        let backup_entries = crate::zipmini::read_zip(&backup_bytes).unwrap();
        assert!(
            backup_entries
                .iter()
                .any(|(n, b)| n == "logs/吉他.md" && String::from_utf8_lossy(b).contains("吉他去留")),
            "备份应保留导入前的旧方向日志"
        );
        // 导入后只保留包内方向/轮次；导出的密钥已脱敏，但同一端点沿用本机已有密钥，不能悄悄抹掉。
        assert!(direction_exists("围棋"));
        assert!(!direction_exists("吉他"));
        assert_eq!(parse_log("围棋").rounds.len(), 1);
        assert!(parse_log("围棋").rounds[0].did != "D4");
        assert_eq!(settings().providers[0].api_key, "sk-import-secret");
        assert!(settings().online());
    }

    #[test]
    fn d4_meta_lines_parse_and_old_logs_stay_compatible() {
        let (_g, _d) = test_root("d4-meta-parse");
        ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        let board = serde_json::json!({
            "type":"board","size":9,"stones":[],"answer":[[4,3],[8,8]],"multi":true
        });
        let summary = control_summary(&board);
        assert_eq!(summary, "board 9 路；答案 D5 I9；多选");
        let choice = serde_json::json!({"type":"choice","options":["甲","乙"],"answer":"乙"});
        assert_eq!(control_summary(&choice), "choice；选项：甲 / 乙；答案：乙");
        let meta = RoundMeta {
            item_index: Some(0),
            item_text: "数气".into(),
            round_kind: ROUND_KIND_RETRY.into(),
            variant: VARIANT_RETRIED.into(),
            variant_prompt: "task-v4".into(),
            control_summary: summary.clone(),
            policy_version: "scaffold-v1".into(),
            hint_budget: 2,
            step_id: String::new(),
            unit_id: String::new(),
        };
        append_round_with_meta(
            "围棋",
            "换情境数气的新题",
            "D5",
            "这次对了",
            "过（本地判定 board-v1）",
            "board-v1",
            &[],
            None,
            &meta,
        )
        .unwrap();
        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("- 地图项：1 · 数气"), "{}", raw);
        assert!(raw.contains("- 轮次：再练 · 变式"), "{}", raw);
        assert!(raw.contains("- 变式：retried · task-v4"), "{}", raw);
        assert!(raw.contains(&format!("- 控件：{}", summary)), "{}", raw);
        let log = parse_log("围棋");
        let r = &log.rounds[0];
        assert_eq!(r.item_index, Some(0));
        assert_eq!(r.item_text, "数气");
        assert_eq!(r.round_kind, ROUND_KIND_RETRY);
        assert_eq!(r.variant, VARIANT_RETRIED);
        assert_eq!(r.variant_prompt, "task-v4");
        assert_eq!(r.control_summary, summary);

        // 旧日志（没有 D4 行）仍能完整解析，字段保持空/None。
        let p = log_path("旧D4").unwrap();
        atomic_write(
            &p,
            "# forge - 旧D4\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [x] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评\n- 判定：过\n".as_bytes(),
        )
        .unwrap();
        let old = parse_log("旧D4");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.rounds[0].item_index, None);
        assert!(old.rounds[0].round_kind.is_empty());
        assert!(old.rounds[0].variant.is_empty());
        assert!(old.rounds[0].control_summary.is_empty());
        assert!(select_next_round(&old).is_none(), "旧日志已全部通过且无元数据，不应臆造巩固项");
    }

    fn d4_append(
        name: &str,
        idx: usize,
        item_text: &str,
        kind: &str,
        variant: &str,
        task: &str,
        did: &str,
    ) {
        let meta = RoundMeta {
            item_index: Some(idx),
            item_text: item_text.to_string(),
            round_kind: kind.to_string(),
            variant: variant.to_string(),
            variant_prompt: if kind.is_empty() { String::new() } else { "task-v4".into() },
            control_summary: "text；开放作答".into(),
            policy_version: String::new(),
            hint_budget: 0,
            step_id: String::new(),
            unit_id: String::new(),
        };
        append_round_with_meta(
            name,
            task,
            did,
            "点评",
            "过",
            "llm-v1",
            &[],
            None,
            &meta,
        )
        .unwrap();
    }

    #[test]
    fn d4_schedule_consolidation_after_2_then_5_rounds() {
        let (_g, _d) = test_root("d4-consolidation");
        let items: Vec<String> = (0..8).map(|i| format!("任务 {}", i)).collect();
        ensure_direction("围棋", "能下完一盘", &items).unwrap();
        // 第 1 轮：item0 通过。尚无到期巩固。
        mark_item("围棋", 0, true);
        d4_append("围棋", 0, &items[0], ROUND_KIND_NORMAL, "", "题0", "答0");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (1, ROUND_KIND_NORMAL));
        // 第 2 轮：item1 通过（只隔 1 轮，item0 还不能巩固）。
        mark_item("围棋", 1, true);
        d4_append("围棋", 1, &items[1], ROUND_KIND_NORMAL, "", "题1", "答1");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (2, ROUND_KIND_NORMAL));
        // 第 3 轮：item2 通过 -> item0 已隔 2 轮，到期巩固。
        mark_item("围棋", 2, true);
        d4_append("围棋", 2, &items[2], ROUND_KIND_NORMAL, "", "题2", "答2");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!(s.index, 0);
        assert_eq!(s.kind, ROUND_KIND_CONSOLIDATION);
        assert_eq!(s.reason, "due-consolidation");
        assert_eq!(s.consolidation_stage, 0);
        // 第 4 轮：item0 巩固通过 -> 下一次巩固需再隔 5 轮；未学项不饿死。
        d4_append("围棋", 0, &items[0], ROUND_KIND_CONSOLIDATION, VARIANT_MODEL, "变式题0", "答0b");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (3, ROUND_KIND_NORMAL));
        // 第 5 轮：item3 通过 -> item1 到期（先于 item2/item0）。
        mark_item("围棋", 3, true);
        d4_append("围棋", 3, &items[3], ROUND_KIND_NORMAL, "", "题3", "答3");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str(), s.consolidation_stage), (1, ROUND_KIND_CONSOLIDATION, 0));
        // 第 6 轮：item1 巩固通过 -> 先回未学项 item4。
        d4_append("围棋", 1, &items[1], ROUND_KIND_CONSOLIDATION, VARIANT_MODEL, "变式题1", "答1b");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (4, ROUND_KIND_NORMAL));
        // 第 7 轮：item4 通过 -> item2 到期。
        mark_item("围棋", 4, true);
        d4_append("围棋", 4, &items[4], ROUND_KIND_NORMAL, "", "题4", "答4");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str(), s.consolidation_stage), (2, ROUND_KIND_CONSOLIDATION, 0));
        // 第 8 轮：item2 巩固通过 -> 先回未学项 item5。
        d4_append("围棋", 2, &items[2], ROUND_KIND_CONSOLIDATION, VARIANT_MODEL, "变式题2", "答2b");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (5, ROUND_KIND_NORMAL));
        // 第 9 轮：item5 通过 -> item0 距首次巩固已隔 5 轮，进入第二次巩固。
        mark_item("围棋", 5, true);
        d4_append("围棋", 5, &items[5], ROUND_KIND_NORMAL, "", "题5", "答5");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!(s.index, 0);
        assert_eq!(s.kind, ROUND_KIND_CONSOLIDATION);
        assert_eq!(s.consolidation_stage, 1);
        // 第二次巩固后 item0 不再重复安排（回到正常未学项 item6，而不是无限循环 item0）。
        d4_append("围棋", 0, &items[0], ROUND_KIND_CONSOLIDATION, VARIANT_MODEL, "变式题0c", "答0c");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!(s.index, 6);
        assert_eq!(s.kind, ROUND_KIND_NORMAL);
    }

    #[test]
    fn d4_schedule_retry_due_normal_order_and_no_starvation() {
        let (_g, _d) = test_root("d4-retry-fair");
        let items: Vec<String> = (0..5).map(|i| format!("任务 {}", i)).collect();
        ensure_direction("围棋", "能下完一盘", &items).unwrap();
        // 首次选未学项，普通顺序不变。
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (0, ROUND_KIND_NORMAL));
        // 第 1 轮失败 -> item0 立即保持 due（再练变式），即使还有未学项。
        mark_item("围棋", 0, false);
        d4_append("围棋", 0, &items[0], ROUND_KIND_NORMAL, "", "题0", "错答");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!(s.index, 0);
        assert_eq!(s.kind, ROUND_KIND_RETRY);
        assert_eq!(s.reason, "due-retry");
        // 再练变式又失败 -> 不连续刷同项，先回到未学项（不饿死新项）。
        d4_append("围棋", 0, &items[0], ROUND_KIND_RETRY, VARIANT_MODEL, "变式题0", "又错");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (1, ROUND_KIND_NORMAL));
        // 新项过后，item0 仍然 due，再次回到再练变式。
        mark_item("围棋", 1, true);
        d4_append("围棋", 1, &items[1], ROUND_KIND_NORMAL, "", "题1", "对答");
        let s = select_next_round(&parse_log("围棋")).unwrap();
        assert_eq!(s.index, 0);
        assert_eq!(s.kind, ROUND_KIND_RETRY);
        // 没有任何 due（旧日志无元数据）时沿用原顺序：先未学，后已无则 None。
        ensure_direction("旧序", "目标", &["一".into(), "二".into()]).unwrap();
        mark_item("旧序", 0, true);
        append_round_meta("旧序", "一", "答", "评", "过", "llm-v1").unwrap();
        let old = parse_log("旧序");
        let s = select_next_round(&old).unwrap();
        assert_eq!((s.index, s.kind.as_str()), (1, ROUND_KIND_NORMAL));
        mark_item("旧序", 1, true);
        assert!(select_next_round(&parse_log("旧序")).is_none());
        // 地图项文字变更后旧索引元数据不串用。
        replace_map("围棋", &["改名0".into(), "任务 1".into()]).unwrap();
        let s = select_next_round(&parse_log("围棋"));
        assert!(s.map_or(true, |x| x.kind.is_empty()));
    }

    #[test]
    fn d4_metadata_survives_export_import_roundtrip() {
        let (_g, _d) = test_root("d4-export-src");
        ensure_direction("围棋", "能下完一盘", &["数气".into(), "落子".into()]).unwrap();
        mark_item("围棋", 0, true);
        d4_append("围棋", 0, "数气", ROUND_KIND_CONSOLIDATION, VARIANT_FALLBACK, "兜底变式题", "答");
        let entries = export_entries().unwrap();
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let _d2 = set_root_for_test("d4-export-dst");
        let files = crate::zipmini::read_zip(&bytes).unwrap();
        import_entries(&files).unwrap();
        let log = parse_log("围棋");
        assert_eq!(log.rounds.len(), 1);
        let r = &log.rounds[0];
        assert_eq!(r.item_index, Some(0));
        assert_eq!(r.round_kind, ROUND_KIND_CONSOLIDATION);
        assert_eq!(r.variant, VARIANT_FALLBACK);
        assert_eq!(r.variant_prompt, "task-v4");
        assert_eq!(r.control_summary, "text；开放作答");
    }

    #[test]
    fn data_dir_override_respects_env_and_falls_back_to_app_config() {
        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_forge = std::env::var("FORGE_DATA_DIR").ok();
        let prev_sparky = std::env::var("SPARKY_DATA_DIR").ok();
        let base = PathBuf::from(r"C:\Users\qa\AppData\Roaming\com.forge.desktop");

        // 清除覆盖：默认回到 app_config_dir/forge
        std::env::remove_var("FORGE_DATA_DIR");
        std::env::remove_var("SPARKY_DATA_DIR");
        assert_eq!(resolve_data_dir(base.clone()), base.join("forge"));

        // SPARKY_DATA_DIR 单独生效；空白值忽略
        std::env::set_var("SPARKY_DATA_DIR", "   ");
        assert_eq!(resolve_data_dir(base.clone()), base.join("forge"));
        std::env::set_var("SPARKY_DATA_DIR", r"D:\qa\sparky");
        assert_eq!(resolve_data_dir(base.clone()), PathBuf::from(r"D:\qa\sparky"));

        // FORGE_DATA_DIR 优先
        std::env::set_var("FORGE_DATA_DIR", r"E:\qa\forge");
        assert_eq!(resolve_data_dir(base.clone()), PathBuf::from(r"E:\qa\forge"));

        match prev_forge {
            Some(v) => std::env::set_var("FORGE_DATA_DIR", v),
            None => std::env::remove_var("FORGE_DATA_DIR"),
        }
        match prev_sparky {
            Some(v) => std::env::set_var("SPARKY_DATA_DIR", v),
            None => std::env::remove_var("SPARKY_DATA_DIR"),
        }
    }

    #[test]
    fn d5_policy_line_writes_and_old_logs_stay_compatible() {
        let (_g, _d) = test_root("d5-policy-line");
        ensure_direction("围棋", "能下完一盘", &["数气".into()]).unwrap();
        let meta = RoundMeta {
            item_index: Some(0),
            item_text: "数气".into(),
            round_kind: ROUND_KIND_CONSOLIDATION.into(),
            variant: VARIANT_MODEL.into(),
            variant_prompt: "task-v4".into(),
            control_summary: "text；开放作答".into(),
            policy_version: "scaffold-v1".into(),
            hint_budget: 1,
            step_id: String::new(),
            unit_id: String::new(),
        };
        append_round_with_meta(
            "围棋",
            "巩固数气",
            "3 口",
            "这次对了",
            "过（模型判定）",
            "llm-v1",
            &[],
            None,
            &meta,
        )
        .unwrap();
        let raw = std::fs::read_to_string(log_path("围棋").unwrap()).unwrap();
        assert!(raw.contains("- 策略：scaffold-v1 · 提示上限 1 级"), "{}", raw);
        let log = parse_log("围棋");
        assert_eq!(log.rounds[0].policy_version, "scaffold-v1");
        assert_eq!(log.rounds[0].hint_budget, 1);

        // 旧日志没有策略行时字段默认为空/0，仍可完整解析。
        let p = log_path("旧策略").unwrap();
        atomic_write(
            &p,
            "# forge - 旧策略\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评\n- 判定：过\n- 提示：1 级\n- 提示 1：先看题\n".as_bytes(),
        )
        .unwrap();
        let old = parse_log("旧策略");
        assert_eq!(old.rounds.len(), 1);
        assert_eq!(old.rounds[0].policy_version, "");
        assert_eq!(old.rounds[0].hint_budget, 0);
        assert_eq!(old.rounds[0].hint_count, 1);
    }

}
