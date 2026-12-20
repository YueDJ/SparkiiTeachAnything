//! FORGE 的本地状态：一块可读可改的 md 日志 + 两个小的 json 配置。
//! 所有文件 IO 都优雅降级，绝不 panic。

use std::path::PathBuf;
use std::sync::OnceLock;

const MARK: &str = "## 地图（草稿，随时改）";
const RECENT_LIMIT: usize = 8;

// DeepSeek 官方 OpenAI 兼容端点 / 模型（api-docs.deepseek.com）：
// base_url=https://api.deepseek.com，deepseek-flash 为便宜档，deepseek-v4-pro 为质量档。
pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-flash";
pub const QUALITY_MODEL_HINT: &str = "deepseek-v4-pro";

static ROOT: OnceLock<PathBuf> = OnceLock::new();

fn root() -> PathBuf {
    ROOT.get()
        .cloned()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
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

pub fn init(dir: std::path::PathBuf) {
    let _ = ROOT.set(dir.clone());
    let _ = std::fs::create_dir_all(dir.join("logs"));
    migrate_legacy_provider();
}

pub fn logs_dir() -> std::path::PathBuf {
    root().join("logs")
}

#[derive(Clone, serde::Serialize)]
pub struct Settings {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    /// 质量档模型：只给 judge 用；缺省等于 model，可用 FORGE_QUALITY_MODEL 兜底。
    pub quality_model: String,
    pub active: String,
}

fn default_settings() -> Settings {
    let model = env_or("FORGE_MODEL", DEFAULT_MODEL);
    let quality_model = env_or("FORGE_QUALITY_MODEL", &model);
    Settings {
        api_key: env_or("FORGE_API_KEY", ""),
        base_url: env_or("FORGE_BASE_URL", DEFAULT_BASE_URL),
        model,
        quality_model,
        active: String::new(),
    }
}

/// 老版本把 OpenAI 的 gpt-4o-mini 写死成默认；用户还没配密钥时直接迁移到 DeepSeek，
/// 避免"接了 DeepSeek 却仍显示旧模型"。已填密钥或自定义过地址的一律不动。
fn migrate_legacy_provider() {
    let path = root().join("settings.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return,
    };
    let v = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => v,
        Err(_) => return,
    };
    let key = v.get("api_key").and_then(|x| x.as_str()).unwrap_or("").trim();
    let base = v
        .get("base_url")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    let model = v.get("model").and_then(|x| x.as_str()).unwrap_or("").trim();
    let legacy = key.is_empty()
        && base == "https://api.openai.com/v1"
        && (model == "gpt-4o-mini" || model.is_empty());
    if !legacy {
        return;
    }
    let mut s = default_settings();
    s.active = v
        .get("active")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if save_settings(&s).is_ok() {
        trace("provider.migrate", true, 0, "旧 OpenAI 默认配置迁移到 DeepSeek");
    }
}

pub fn settings() -> Settings {
    let mut s = default_settings();
    let text = match std::fs::read_to_string(root().join("settings.json")) {
        Ok(t) => t,
        Err(_) => return s,
    };
    let v = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => v,
        Err(_) => return s,
    };
    // 文件存在时以文件为准（api_key 允许写空来关掉模型），
    // 环境变量只在文件缺失/损坏时兜底。
    if let Some(x) = v.get("api_key").and_then(|x| x.as_str()) {
        s.api_key = x.trim().to_string();
    }
    if let Some(x) = v.get("base_url").and_then(|x| x.as_str()) {
        if !x.trim().is_empty() {
            s.base_url = x.trim().trim_end_matches('/').to_string();
        }
    }
    if let Some(x) = v.get("model").and_then(|x| x.as_str()) {
        if !x.trim().is_empty() {
            s.model = x.trim().to_string();
        }
    }
    if let Some(x) = v.get("active").and_then(|x| x.as_str()) {
        s.active = x.trim().to_string();
    }
    // 质量档：文件里显式写了以文件为准；否则缺省等于 model，但允许
    // FORGE_QUALITY_MODEL 兜底（这样老配置文件也能吃到环境变量）。
    match v.get("quality_model").and_then(|x| x.as_str()) {
        Some(x) if !x.trim().is_empty() => s.quality_model = x.trim().to_string(),
        _ => s.quality_model = env_or("FORGE_QUALITY_MODEL", &s.model),
    }
    s
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    let dir = root();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建配置目录失败：{}", e))?;
    let mut out = s.clone();
    if out.quality_model.trim().is_empty() {
        out.quality_model = out.model.clone();
    }
    let body = serde_json::to_string_pretty(&out).map_err(|e| format!("序列化配置失败：{}", e))?;
    std::fs::write(dir.join("settings.json"), body)
        .map_err(|e| format!("写配置失败：{}", e))
}

/// 调用追踪：追加一行 JSONL 到 <root>/trace.jsonl。
/// 只写独立文件，不进 logs/ 的学习日志、不污染 md；IO 一律优雅降级。
pub fn trace(stage: &str, ok: bool, tokens: u64, note: &str) {
    let line = match serde_json::to_string(&serde_json::json!({
        "ts": chrono::Utc::now().to_rfc3339(),
        "stage": stage,
        "ok": ok,
        "tokens": tokens,
        "note": one_line(note, " / "),
    })) {
        Ok(s) => s,
        Err(_) => return,
    };
    let dir = root();
    let _ = std::fs::create_dir_all(&dir);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("trace.jsonl"))
    {
        let _ = writeln!(f, "{}", line);
    }
}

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
    let text = match std::fs::read_to_string(root().join("usage.json")) {
        Ok(t) => t,
        Err(_) => return u,
    };
    let v = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => v,
        Err(_) => return u,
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
        let _ = std::fs::write(root().join("usage.json"), body);
    }
}

#[derive(Clone, serde::Serialize)]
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

pub struct Log {
    pub goal: String,
    pub items: Vec<MapItem>,
    pub recent: Vec<String>,
    pub last_note: String,
}

fn empty_log() -> Log {
    Log {
        goal: String::new(),
        items: Vec::new(),
        recent: Vec::new(),
        last_note: String::new(),
    }
}

pub fn parse_log(name: &str) -> Log {
    let path = match log_path(name) {
        Some(p) => p,
        None => return empty_log(),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return empty_log(),
    };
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
    for l in &refs {
        let t = l.trim();
        if t.starts_with("- 练的：") || t.starts_with("- 哪里不对：") {
            recent.push(t.to_string());
        }
        if let Some(v) = t.strip_prefix("- 哪里不对：") {
            last_note = v.trim().to_string();
        }
    }
    if recent.len() > RECENT_LIMIT {
        recent = recent[recent.len() - RECENT_LIMIT..].to_vec();
    }

    Log {
        goal,
        items,
        recent,
        last_note,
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
    std::fs::write(&path, out).map_err(|e| format!("写日志失败：{}", e))
}

/// 只改第 index 个地图项的状态字符，其余字节原样保留。
pub fn mark_item(name: &str, index: usize, passed: bool) {
    let path = match log_path(name) {
        Some(p) => p,
        None => return,
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return,
    };
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let refs: Vec<&str> = lines
        .iter()
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    let (start, end) = map_bounds(&refs);
    let mut n = 0usize;
    for i in start..end {
        let line = lines[i].trim_end_matches('\r');
        if parse_item(line).is_none() {
            continue;
        }
        if n == index {
            let mut new_line: Option<String> = None;
            if let Some(rest) = line.strip_prefix("- [") {
                let mut cs = rest.chars();
                if cs.next().is_some() {
                    let tail = cs.as_str();
                    if tail.starts_with("] ") {
                        new_line = Some(format!(
                            "- [{}]{}",
                            if passed { "x" } else { "·" },
                            &tail[1..]
                        ));
                    }
                }
            }
            if let Some(nl) = new_line {
                lines[i] = nl;
            }
            break;
        }
        n += 1;
    }
    let _ = std::fs::write(&path, lines.join("\n"));
}

pub fn append_round(name: &str, task: &str, did: &str, feedback: &str) -> Result<(), String> {
    let safe = safe_name(name);
    if safe.is_empty() {
        return Err("方向名不能为空".into());
    }
    let path = log_path(&safe).ok_or_else(|| "日志路径无效".to_string())?;
    if !path.exists() {
        ensure_direction(&safe, "", &[])?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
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
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| format!("打开日志失败：{}", e))?;
    f.write_all(block.as_bytes())
        .map_err(|e| format!("写日志失败：{}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_completes_a_round() {
        let d = std::env::temp_dir().join(format!("forge-kernel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        init(d.clone());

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

        let g = list_directions().into_iter().find(|x| x.name == "围棋").unwrap();
        assert_eq!((g.done, g.total), (1, 3));
        set_current("围棋");
        assert_eq!(current_direction(), "围棋");

        add_usage(120);
        assert_eq!((usage().total_tokens, usage().calls), (120, 1));
    }

    #[test]
    fn offline_fallback_still_gives_a_round() {
        let s = Settings {
            api_key: String::new(),
            base_url: "https://api.openai.com/v1".into(),
            model: "test".into(),
            quality_model: "test".into(),
            active: String::new(),
        };
        let (c, tokens) =
            tauri::async_runtime::block_on(crate::llm::clarify("想学围棋", &s)).unwrap();
        assert_eq!(tokens, 0);
        assert!(!c.map.is_empty() && !c.goal.is_empty() && !c.reply.is_empty());
        let (r, _) = tauri::async_runtime::block_on(
            crate::llm::make_round(&c.goal, &c.map[0], "", &s),
        )
        .unwrap();
        assert!(!r.task.is_empty());
        assert!(!r.look_html.is_empty());
        assert_eq!(r.control.get("type").and_then(|x| x.as_str()), Some("board"));
        let (j, _) = tauri::async_runtime::block_on(
            crate::llm::judge(&c.goal, &r.task, "C3", "", &s),
        )
        .unwrap();
        assert!(j.feedback.is_empty() && !j.passed);
    }
}
