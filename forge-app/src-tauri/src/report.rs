//! D3 跨轮复盘与学习报告：从真实 md 日志派生本地统计版报告，可选模型润色。
//! 报告独立保存在 `logs/reviews/<方向>.md`，不修改每轮 md 日志；导出/导入随 logs/ 一起携带。

use std::time::Instant;

use serde::Serialize;

use crate::cancel::CancelToken;
use crate::llm;
use crate::state::{self, ProviderConfig};

pub const REPORT_TYPE_LOCAL: &str = "本地统计版";
pub const REPORT_TYPE_POLISHED: &str = "本地统计版 + 模型润色";
pub const MAX_REPORT_POLISH_CHARS: usize = 360;
pub const MAX_CITED_ROUNDS: usize = 20;
const MAX_TAG_ROWS: usize = 5;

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

fn flatten_ws(raw: &str) -> String {
    raw.replace("```", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn one_line(s: &str, sep: &str) -> String {
    s.replace('\r', " ").replace('\n', sep).trim().to_string()
}

fn verdict_passed(v: &str) -> Option<bool> {
    let t = v.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("过") {
        return Some(true);
    }
    if t.starts_with("再练") {
        return Some(false);
    }
    if t.contains("离线自评") || t.contains("未计入进度") {
        return None;
    }
    None
}

#[derive(Clone, Debug, Serialize)]
pub struct RoundCite {
    /// 1-based round index in log order.
    pub index: usize,
    pub ts: String,
    pub task: String,
    pub verdict: String,
    pub passed: Option<bool>,
    pub verifier: String,
    pub misconception: String,
    pub error_point: String,
    pub attribution: String,
    pub next_focus: String,
    pub feedback: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct NotebookCite {
    pub tag: String,
    pub count: u32,
    pub last_error_point: String,
    pub last_seen: String,
    /// 1-based source round indices (after D2 merge/remove overrides).
    pub rounds: Vec<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VerifierStat {
    pub verifier: String,
    pub total: u32,
    pub pass: u32,
    pub retry: u32,
    pub unknown: u32,
    pub rounds: Vec<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Trend {
    /// 进步 / 退步 / 持平 / 数据不足
    pub label: String,
    pub detail: String,
    pub insufficient: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReportSummary {
    pub direction: String,
    pub goal: String,
    pub done: u32,
    pub total: u32,
    pub current_item: String,
    pub items: Vec<state::MapItem>,
    pub rounds_total: usize,
    pub rounds: Vec<RoundCite>,
    pub round_indices: Vec<usize>,
    pub pass_count: u32,
    pub retry_count: u32,
    pub unknown_count: u32,
    pub verifiers: Vec<VerifierStat>,
    pub notebook: Vec<NotebookCite>,
    pub trend: Trend,
    pub suggestions: Vec<String>,
    pub legacy_note: String,
    pub context: state::DirectionContext,
}

#[derive(Clone, serde::Serialize, Debug)]
pub struct ReportView {
    pub markdown: String,
    pub path: String,
    pub generated_at: String,
    /// 本地统计版 / 本地统计版 + 模型润色
    pub label: String,
    pub polished: bool,
    pub offline: bool,
    pub degraded: bool,
    pub error: String,
    pub prompt_version: String,
}

#[derive(Clone, Debug)]
pub struct ReportOutcome {
    pub view: ReportView,
    pub tokens: u64,
}

fn round_ref_list(rounds: &[usize]) -> String {
    if rounds.is_empty() {
        return "无".to_string();
    }
    let list = rounds
        .iter()
        .map(|n| format!("第 {} 轮", n))
        .collect::<Vec<_>>()
        .join("、");
    list
}

fn build_trend(rounds: &[RoundCite]) -> Trend {
    let judged: Vec<&RoundCite> = rounds.iter().filter(|r| r.passed.is_some()).collect();
    if judged.is_empty() {
        if rounds.is_empty() {
            return Trend {
                label: "数据不足".into(),
                detail: "还没有逐轮判定记录，无法判断进步或退步。".into(),
                insufficient: true,
            };
        }
        return Trend {
            label: "数据不足".into(),
            detail: "现有轮次没有明确判定（可能为离线自评或旧格式），暂不判断进步或退步。".into(),
            insufficient: true,
        };
    }
    let pass = judged.iter().filter(|r| r.passed == Some(true)).count();
    let retry = judged.len().saturating_sub(pass);
    let recent = judged.last().unwrap();
    let recent_txt = format!(
        "第 {} 轮{}",
        recent.index,
        if recent.passed == Some(true) { "过" } else { "再练" }
    );
    if judged.len() < 4 {
        return Trend {
            label: "数据不足".into(),
            detail: format!(
                "仅 {} 轮有明确判定（{} 过 / {} 再练，最近：{}）；至少 4 轮才比较前后变化，暂不判断进步或退步。",
                judged.len(),
                pass,
                retry,
                recent_txt
            ),
            insufficient: true,
        };
    }
    let mid = judged.len() / 2;
    let early = &judged[..mid];
    let late = &judged[mid..];
    let early_pass = early.iter().filter(|r| r.passed == Some(true)).count() as u64;
    let late_pass = late.iter().filter(|r| r.passed == Some(true)).count() as u64;
    let early_len = early.len() as u64;
    let late_len = late.len() as u64;
    let left = late_pass * early_len;
    let right = early_pass * late_len;
    let label = if left > right {
        "进步"
    } else if left < right {
        "退步"
    } else {
        "持平"
    };
    let early_first = early.first().map(|r| r.index).unwrap_or(0);
    let early_last = early.last().map(|r| r.index).unwrap_or(0);
    let late_first = late.first().map(|r| r.index).unwrap_or(0);
    let late_last = late.last().map(|r| r.index).unwrap_or(0);
    Trend {
        label: label.to_string(),
        detail: format!(
            "前半（第 {}–{} 轮）{}/{} 过 → 后半（第 {}–{} 轮）{}/{} 过（最近：{}）",
            early_first,
            early_last,
            early_pass,
            early_len,
            late_first,
            late_last,
            late_pass,
            late_len,
            recent_txt
        ),
        insufficient: false,
    }
}

fn build_summary(name: &str) -> ReportSummary {
    let log = state::parse_log(name);
    let context = state::direction_context(name);
    let mut rounds: Vec<RoundCite> = Vec::new();
    let mut pass_count = 0u32;
    let mut retry_count = 0u32;
    let mut unknown_count = 0u32;
    for (i, r) in log.rounds.iter().enumerate() {
        let passed = verdict_passed(&r.verdict);
        match passed {
            Some(true) => pass_count += 1,
            Some(false) => retry_count += 1,
            None => unknown_count += 1,
        }
        rounds.push(RoundCite {
            index: i + 1,
            ts: r.ts.trim().to_string(),
            task: one_line(&r.task, " "),
            verdict: one_line(&r.verdict, " "),
            passed,
            verifier: r.verifier.trim().to_string(),
            misconception: r.misconception.trim().to_string(),
            error_point: one_line(&r.error_point, " "),
            attribution: r.attribution.trim().to_string(),
            next_focus: one_line(&r.next_focus, " "),
            feedback: one_line(&r.feedback, " "),
        });
    }
    let mut verifiers: Vec<VerifierStat> = Vec::new();
    for r in &rounds {
        let key = if r.verifier.trim().is_empty() {
            "未记录".to_string()
        } else {
            r.verifier.trim().to_string()
        };
        let stat = if let Some(v) = verifiers.iter_mut().find(|v| v.verifier == key) {
            v
        } else {
            verifiers.push(VerifierStat {
                verifier: key,
                total: 0,
                pass: 0,
                retry: 0,
                unknown: 0,
                rounds: Vec::new(),
            });
            verifiers.last_mut().unwrap()
        };
        stat.total += 1;
        match r.passed {
            Some(true) => stat.pass += 1,
            Some(false) => stat.retry += 1,
            None => stat.unknown += 1,
        }
        stat.rounds.push(r.index);
    }
    verifiers.sort_by(|a, b| {
        b.total
            .cmp(&a.total)
            .then_with(|| a.verifier.cmp(&b.verifier))
    });

    let refs = state::misconception_round_refs(name);
    let notebook: Vec<NotebookCite> = state::notebook_entries(name)
        .into_iter()
        .map(|e| {
            let rounds = refs
                .iter()
                .find(|(t, _)| t == &e.tag)
                .map(|(_, rs)| rs.clone())
                .unwrap_or_default();
            NotebookCite {
                tag: e.tag,
                count: e.count,
                last_error_point: one_line(&e.last_error_point, " "),
                last_seen: e.last_seen,
                rounds,
            }
        })
        .collect();

    let trend = build_trend(&rounds);
    let round_indices: Vec<usize> = rounds.iter().map(|r| r.index).collect();
    let mut summary = ReportSummary {
        direction: name.trim().to_string(),
        goal: log.goal.trim().to_string(),
        done: context.done,
        total: context.total,
        current_item: context.current_item.clone(),
        items: log.items.clone(),
        rounds_total: rounds.len(),
        rounds,
        round_indices,
        pass_count,
        retry_count,
        unknown_count,
        verifiers,
        notebook,
        trend,
        suggestions: Vec::new(),
        legacy_note: one_line(&log.last_note, " "),
        context,
    };
    summary.suggestions = build_suggestions(&summary);
    summary
}

fn push_suggestion(out: &mut Vec<String>, candidate: String) {
    let c = candidate.trim().to_string();
    if c.is_empty() || out.len() >= 2 || out.iter().any(|x| x == &c) {
        return;
    }
    out.push(c);
}

fn build_suggestions(s: &ReportSummary) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();

    if let Some(nb) = s.notebook.first() {
        let source = if nb.rounds.is_empty() {
            "见错因本".to_string()
        } else {
            format!("来源：{}", round_ref_list(&nb.rounds))
        };
        let focus = if nb.last_error_point.trim().is_empty() {
            "对照错点再检查一次".to_string()
        } else {
            cap_chars(&nb.last_error_point, 36)
        };
        if nb.count >= 2 {
            push_suggestion(&mut out, format!(
                "优先攻克反复出现的错因「{}」（错 {} 次，{}）：下次先做到「{}」。",
                nb.tag, nb.count, source, focus
            ));
        } else {
            push_suggestion(&mut out, format!(
                "留意错因「{}」（{}）：下次先做到「{}」。",
                nb.tag, source, focus
            ));
        }
    }

    let recent_retry = s.rounds.iter().rev().find(|r| r.passed == Some(false));
    if s.trend.label == "退步" {
        if let Some(r) = recent_retry {
            push_suggestion(&mut out, format!(
                "第 {} 轮又出现「再练」（题：{}）：先回看该轮错因再重做一题。",
                r.index,
                cap_chars(&r.task, 24)
            ));
        }
    }
    if !s.current_item.trim().is_empty() {
        push_suggestion(&mut out, format!(
            "继续当前地图项：{}（进度 {}/{}）。",
            cap_chars(&s.current_item, 30),
            s.done,
            s.total
        ));
    } else if s.total > 0 && s.done >= s.total {
        push_suggestion(&mut out, "地图项已全部完成，可以重画更进阶的地图，或隔天做一次综合复盘。".to_string());
    }
    if out.len() < 2 && s.trend.insufficient && !s.rounds.is_empty() {
        push_suggestion(&mut out, format!(
            "当前有效判定 {} 轮：再积累几轮（至少 4 轮有明确判定）后再比较前后变化。",
            s.pass_count + s.retry_count
        ));
    }
    if out.is_empty() {
        if s.rounds.is_empty() && !s.legacy_note.is_empty() {
            push_suggestion(&mut out, "当前仅有旧格式最近点评：先完成一轮带判定的练习，再回来生成复盘。".into());
        } else if s.rounds.is_empty() {
            push_suggestion(&mut out, "先完成第一轮练习并记录，再回来生成阶段复盘。".into());
        } else {
            push_suggestion(&mut out, "继续保持当前节奏，完成下一轮练习后再回来复盘。".into());
        }
    }
    out.truncate(2);
    out
}

fn item_marker(state: &str) -> &'static str {
    match state {
        "x" => "[x]",
        "·" | "*" => "[·]",
        "s" => "[s]",
        _ => "[ ]",
    }
}

fn item_label(state: &str) -> &'static str {
    match state {
        "x" => "已完成",
        "·" | "*" => "进行中",
        "s" => "已跳过",
        _ => "待开始",
    }
}

/// 本地统计版正文（不含报告头/模型润色段），完全由 ReportSummary 确定性生成。
pub fn render_local_body(s: &ReportSummary) -> String {
    let mut out = String::new();

    out.push_str("## 一、做过的项与进度（本地统计版）\n\n");
    if s.total == 0 {
        out.push_str(&format!("进度：0/0；暂无地图项。\n"));
    } else {
        let current_label: String = if s.current_item.trim().is_empty() {
            if s.done >= s.total {
                "地图已完成".to_string()
            } else {
                "暂无可开始的地图项".to_string()
            }
        } else {
            cap_chars(&s.current_item, 40)
        };
        out.push_str(&format!(
            "进度：{}/{}；当前：{}。\n",
            s.done, s.total, current_label
        ));
        for (i, item) in s.items.iter().take(30).enumerate() {
            out.push_str(&format!(
                "- {} {}（{}）\n",
                item_marker(&item.state),
                cap_chars(&one_line(&item.text, " "), 60),
                item_label(&item.state)
            ));
            if i + 1 == 30 && s.items.len() > 30 {
                out.push_str(&format!("- ……共 {} 项（显示前 30 项）\n", s.items.len()));
                break;
            }
        }
    }
    if !s.legacy_note.is_empty() {
        out.push_str(&format!(
            "旧格式最近点评：{}\n",
            cap_chars(&s.legacy_note, 80)
        ));
    }
    out.push('\n');

    out.push_str("## 二、反复出现的错因（本地统计版：错因本聚合）\n\n");
    if s.notebook.is_empty() {
        out.push_str("错因本暂无聚合错因（通过、离线未归因、未结构化或已移除的标签不进入错因本）。\n");
    } else {
        for nb in s.notebook.iter().take(MAX_TAG_ROWS) {
            let src = if nb.rounds.is_empty() {
                "来源：错因本聚合".to_string()
            } else {
                format!("来源：{}", round_ref_list(&nb.rounds))
            };
            let ep = if nb.last_error_point.trim().is_empty() {
                "未记录具体错点".to_string()
            } else {
                format!("最近错点：{}", cap_chars(&nb.last_error_point, 48))
            };
            out.push_str(&format!(
                "- 「{}」×{} · {} · {} · 最近出现：{}\n",
                nb.tag,
                nb.count,
                src,
                ep,
                if nb.last_seen.trim().is_empty() {
                    "未记录"
                } else {
                    nb.last_seen.trim()
                }
            ));
        }
        if s.notebook.len() > MAX_TAG_ROWS {
            out.push_str(&format!(
                "- ……共 {} 类错因（按频率显示前 {} 类）\n",
                s.notebook.len(),
                MAX_TAG_ROWS
            ));
        }
    }
    out.push('\n');

    out.push_str("## 三、判分结果与变化（本地统计版）\n\n");
    out.push_str(&format!(
        "轮次统计：共 {} 轮；过 {} 次 / 再练 {} 次 / 无明确判定 {} 次。\n",
        s.rounds_total, s.pass_count, s.retry_count, s.unknown_count
    ));
    if s.verifiers.is_empty() {
        out.push_str("- verifier：暂无记录。\n");
    } else {
        for v in &s.verifiers {
            out.push_str(&format!(
                "- verifier {}：{} 次（过 {} / 再练 {} / 无明确判定 {}）· 来源：{}\n",
                v.verifier,
                v.total,
                v.pass,
                v.retry,
                v.unknown,
                round_ref_list(&v.rounds)
            ));
        }
    }
    out.push_str(&format!(
        "- 判分变化：{} — {}\n",
        s.trend.label, s.trend.detail
    ));
    let recent: Vec<&RoundCite> = s.rounds.iter().rev().take(3).collect();
    if !recent.is_empty() {
        let parts: Vec<String> = recent
            .iter()
            .rev()
            .map(|r| {
                let v = match r.passed {
                    Some(true) => "过",
                    Some(false) => "再练",
                    None => "无明确判定",
                };
                format!(
                    "第 {} 轮 {}（{}）",
                    r.index,
                    v,
                    if r.verifier.is_empty() {
                        "verifier 未记录"
                    } else {
                        &r.verifier
                    }
                )
            })
            .collect();
        out.push_str(&format!("- 最近判定：{}\n", parts.join("；")));
    }
    out.push('\n');

    out.push_str("## 四、下一步建议（本地统计版）\n\n");
    for (i, sug) in s.suggestions.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, sug));
    }
    out.push('\n');

    out.push_str("## 五、来源轮次（可核对）\n\n");
    if s.rounds.is_empty() {
        if !s.legacy_note.is_empty() {
            out.push_str("还没有逐轮时间标题（旧格式日志），仅有最近点评：");
            out.push_str(&cap_chars(&s.legacy_note, 100));
            out.push_str("；以上统计不做推算。\n");
        } else {
            out.push_str("还没有逐轮记录。\n");
        }
    } else {
        if s.rounds.len() > MAX_CITED_ROUNDS {
            out.push_str(&format!(
                "共 {} 轮，以下列出最近 {} 轮；完整记录见 {}.md。\n",
                s.rounds.len(),
                MAX_CITED_ROUNDS,
                s.direction
            ));
        }
        for r in s.rounds.iter().rev().take(MAX_CITED_ROUNDS).rev() {
            let attribution = if !r.misconception.is_empty() || !r.error_point.is_empty() {
                let tag = if r.misconception.is_empty() {
                    String::new()
                } else {
                    format!("[{}] ", r.misconception)
                };
                format!("错因：{}{}", tag, r.error_point)
            } else if r.attribution == "structured" {
                "错因：无（结构化归因未发现明显误解）".to_string()
            } else if r.attribution == "offline" {
                "归因：离线未归因".to_string()
            } else if r.attribution == "unavailable" {
                "归因：未结构化".to_string()
            } else {
                "归因：未记录".to_string()
            };
            out.push_str(&format!(
                "- 第 {} 轮 · {} · 题：{} · 判定：{} · verifier：{} · {} · 点评：{}\n",
                r.index,
                if r.ts.is_empty() { "时间未记录" } else { &r.ts },
                cap_chars(&r.task, 36),
                if r.verdict.is_empty() {
                    "未记录".to_string()
                } else {
                    cap_chars(&r.verdict, 40)
                },
                if r.verifier.is_empty() {
                    "未记录"
                } else {
                    &r.verifier
                },
                attribution,
                cap_chars(&r.feedback, 60)
            ));
        }
    }
    out
}

/// 组合完整报告 Markdown：报告头（含类型/润色状态/数据来源）+ 本地统计正文 + 模型润色段。
pub fn compose_markdown(
    name: &str,
    s: &ReportSummary,
    generated_at: &str,
    polished: bool,
    polish_status: &str,
    polish: Option<&str>,
) -> String {
    let label = if polished && polish.is_some() {
        REPORT_TYPE_POLISHED
    } else {
        REPORT_TYPE_LOCAL
    };
    let mut out = String::new();
    out.push_str(&format!("# 阶段复盘 · {}\n\n", name.trim()));
    out.push_str(&format!("- 生成时间：{}\n", one_line(generated_at, " ")));
    out.push_str(&format!("- 报告类型：{}\n", label));
    out.push_str(&format!("- 模型润色状态：{}\n", one_line(polish_status, " ")));
    out.push_str(&format!("- 提示词版本：{}\n", llm::PROMPT_VERSION_REPORT));
    out.push_str(&format!(
        "- 数据来源：{}.md（共 {} 轮记录；地图 {}/{}）\n\n",
        name.trim(),
        s.rounds_total,
        s.done,
        s.total
    ));
    out.push_str(&render_local_body(s));
    out.push('\n');
    match polish {
        Some(text) => {
            out.push_str("## 六、模型润色（模型补充，不改变以上统计与判定）\n\n");
            out.push_str(text.trim());
            out.push('\n');
        }
        None => {
            out.push_str("## 六、模型润色\n\n");
            out.push_str(&format!(
                "模型润色未生成（{}）；以上为本地统计版。\n",
                one_line(polish_status, " ")
            ));
        }
    }
    out
}

fn build_view(
    name: &str,
    markdown: String,
    generated_at: String,
    polished: bool,
    offline: bool,
    degraded: bool,
    error: String,
) -> ReportView {
    let path = state::report_path(name)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    ReportView {
        markdown,
        path,
        generated_at,
        label: if polished {
            REPORT_TYPE_POLISHED.to_string()
        } else {
            REPORT_TYPE_LOCAL.to_string()
        },
        polished,
        offline,
        degraded,
        error,
        prompt_version: llm::PROMPT_VERSION_REPORT.to_string(),
    }
}

pub fn save_report(name: &str, markdown: &str) -> Result<(), String> {
    let path = state::report_path(name).ok_or_else(|| "方向名无效".to_string())?;
    state::atomic_write(&path, markdown.as_bytes()).map_err(|e| format!("写阶段复盘失败：{}", e))
}

/// 读取独立存储的阶段复盘文件，恢复展示所需的元数据；文件不存在/损坏返回 None。
pub fn load_report(name: &str) -> Option<ReportView> {
    let path = state::report_path(name)?;
    let text = state::read_text_recover(&path, |t| {
        t.contains("# 阶段复盘") && !t.trim().is_empty()
    })?;
    let mut generated_at = String::new();
    let mut label = REPORT_TYPE_LOCAL.to_string();
    let mut status = String::new();
    let mut prompt_version = llm::PROMPT_VERSION_REPORT.to_string();
    for line in text.lines().take(12) {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("- 生成时间：") {
            generated_at = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("- 报告类型：") {
            label = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("- 模型润色状态：") {
            status = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("- 提示词版本：") {
            let pv = v.trim();
            if !pv.is_empty() {
                prompt_version = pv.to_string();
            }
        }
    }
    let polished = label == REPORT_TYPE_POLISHED;
    let offline = status.contains("未配置模型");
    let degraded = !polished;
    let error = if polished {
        String::new()
    } else if status.is_empty() {
        "模型润色未生成".to_string()
    } else {
        status
    };
    Some(ReportView {
        markdown: text,
        path: path.to_string_lossy().to_string(),
        generated_at,
        label,
        polished,
        offline,
        degraded,
        error,
        prompt_version,
    })
}

fn prompt_report_polish(name: &str, s: &ReportSummary, local_body: &str) -> String {
    format!(
        "你是一位学习教练，只负责把下面已经由本地统计算好的阶段复盘润色成更好读的补充说明。\n方向：{}\n目标：{}\n\n以下是唯一可用的日志统计摘要（全部来自真实记录，含轮次编号）：\n{}\n\n硬约束：\n1) 只能基于上面的摘要润色，不得编造任何摘要里没有的记录、错因、轮次、分数或判定；引用轮次只能用摘要里出现的编号。\n2) 不要对用户输出新的「过/再练」判定，不要改写已有判定或统计数字，不要假装重新判分。\n3) 只输出 2–4 句中文纯文本，总长不超过 {} 字；不要标题、列表、markdown、JSON、引号。\n只输出润色正文。",
        name.trim(),
        s.goal.trim(),
        local_body.trim(),
        MAX_REPORT_POLISH_CHARS
    )
}

/// 模型润色清洗：压平空白、去围栏/引号、去前缀，硬上限 MAX_REPORT_POLISH_CHARS。
pub fn clean_report_polish(raw: &str) -> Option<String> {
    let flat = flatten_ws(raw);
    let mut t = flat
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '“' || c == '”')
        .trim()
        .to_string();
    for prefix in ["模型润色：", "润色：", "补充说明："] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest.trim().to_string();
            break;
        }
    }
    if t.is_empty() {
        return None;
    }
    Some(cap_chars(&t, MAX_REPORT_POLISH_CHARS))
}

fn cited_round_numbers(text: &str) -> Vec<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '第' {
            let mut j = i + 1;
            let mut digits = String::new();
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == ' ' || chars[j] == '　') {
                if chars[j].is_ascii_digit() {
                    digits.push(chars[j]);
                }
                j += 1;
            }
            if !digits.is_empty() && j < chars.len() && chars[j] == '轮' {
                if let Ok(n) = digits.parse::<usize>() {
                    out.push(n);
                }
                i = j;
            }
        }
        i += 1;
    }
    out
}

/// 校验模型润色：不得输出新的判定用语，不得引用摘要里不存在的轮次。
pub fn validate_report_polish(text: &str, allowed_rounds: &[usize]) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("内容为空".into());
    }
    // 只拦截“改判/新判定”的断言；允许模型在润色里如实引用已有轮次的判定
    // （如“第 1 轮判定为再练”——真实模型常用这种复盘句式，不能误杀整段润色）。
    const BANNED: [&str; 9] = [
        "判定改为",
        "改为过",
        "改为再练",
        "重新判定",
        "改判为",
        "你通过了",
        "你已通过",
        "本轮判为过",
        "本轮判为再练",
    ];
    for b in BANNED {
        if text.contains(b) {
            return Err(format!("包含新的判定用语「{}」", b));
        }
    }
    for n in cited_round_numbers(text) {
        if !allowed_rounds.contains(&n) {
            return Err(format!("引用了不存在的第 {} 轮", n));
        }
    }
    Ok(())
}

fn trace_report(
    started: Instant,
    model: &str,
    result: &str,
    tokens: u64,
    error: &str,
    note: &str,
) {
    state::trace_event(
        state::TraceEvent::new("report", result, tokens, error)
            .duration(started.elapsed().as_millis() as u64)
            .model(model)
            .prompt(llm::PROMPT_VERSION_REPORT)
            .note(note),
    );
}

/// 生成并保存阶段复盘（覆盖上一份报告为最新）：本地模板始终可用；配置模型时额外润色，失败/离线/不合规均回退本地统计版并明确标注。
pub async fn generate_report(
    name: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<ReportOutcome, String> {
    let started = Instant::now();
    let model = llm::chosen_model(p, &p.quality_model).to_string();
    let summary = build_summary(name);
    let generated_at = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    let note = format!(
        "rounds={};notebook={};polished=false",
        summary.rounds_total,
        summary.notebook.len()
    );

    if !p.configured() {
        let status = "未生成（未配置模型）";
        let markdown = compose_markdown(name, &summary, &generated_at, false, status, None);
        save_report(name, &markdown)?;
        trace_report(
            started,
            &model,
            "degraded",
            0,
            "未配置模型，使用本地统计版",
            &note,
        );
        let view = build_view(
            name,
            markdown,
            generated_at,
            false,
            true,
            true,
            status.to_string(),
        );
        return Ok(ReportOutcome { view, tokens: 0 });
    }

    let local_body = render_local_body(&summary);
    let prompt = prompt_report_polish(name, &summary, &local_body);
    let result = llm::ask_model(&prompt, &p.quality_model, p, cancel).await;
    let (content, tokens) = match result {
        Ok((c, t, _)) => (c, t),
        Err(e) => {
            let trace_msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.trace_detail()
            };
            let msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.summary()
            };
            let res = if e.is_cancelled() { "cancelled" } else { "degraded" };
            trace_report(started, &model, res, 0, &trace_msg, &note);
            if e.is_cancelled() {
                return Err("已取消".into());
            }
            let status = format!("未生成（模型调用失败：{}）", cap_chars(&msg, 60));
            let markdown = compose_markdown(name, &summary, &generated_at, false, &status, None);
            save_report(name, &markdown)?;
            let view = build_view(
                name,
                markdown,
                generated_at,
                false,
                false,
                true,
                status,
            );
            return Ok(ReportOutcome { view, tokens: 0 });
        }
    };

    let cleaned = match clean_report_polish(&content) {
        Some(c) => c,
        None => {
            let status = "未生成（模型返回空内容）";
            trace_report(started, &model, "degraded", tokens, status, &note);
            let markdown = compose_markdown(name, &summary, &generated_at, false, status, None);
            save_report(name, &markdown)?;
            let view = build_view(
                name,
                markdown,
                generated_at,
                false,
                false,
                true,
                status.to_string(),
            );
            return Ok(ReportOutcome { view, tokens });
        }
    };
    let validation = validate_report_polish(&cleaned, &summary.round_indices);
    if let Err(reason) = validation {
        let status = format!("未生成（模型输出未通过校验：{}）", cap_chars(&reason, 48));
        trace_report(started, &model, "degraded", tokens, &reason, &note);
        let markdown = compose_markdown(name, &summary, &generated_at, false, &status, None);
        save_report(name, &markdown)?;
        let view = build_view(
            name,
            markdown,
            generated_at,
            false,
            false,
            true,
            status,
        );
        return Ok(ReportOutcome { view, tokens });
    }

    let markdown = compose_markdown(
        name,
        &summary,
        &generated_at,
        true,
        "已生成",
        Some(&cleaned),
    );
    save_report(name, &markdown)?;
    let ok_note = format!(
        "rounds={};notebook={};polished=true",
        summary.rounds_total,
        summary.notebook.len()
    );
    trace_report(started, &model, "ok", tokens, "", &ok_note);
    let view = build_view(
        name,
        markdown,
        generated_at,
        true,
        false,
        false,
        String::new(),
    );
    Ok(ReportOutcome { view, tokens })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{self, RoundAttribution};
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
        serde_json::json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"total_tokens": 41}
        })
        .to_string()
    }

    fn attr(status: &str, tag: &str, ep: &str, nf: &str) -> RoundAttribution {
        RoundAttribution {
            status: status.into(),
            error_point: ep.into(),
            misconception: tag.into(),
            next_focus: nf.into(),
        }
    }

    fn seed_direction(name: &str) {
        state::ensure_direction(
            name,
            "能独立数清一块棋的气",
            &["数方向".into(), "数气".into(), "落子".into()],
        )
        .unwrap();
        // 5 representative rounds: retry, retry, retry, pass, retry => 进步 (later half 1/3 vs early 0/2)
        state::append_round_with_context(
            name,
            "数右边一块棋的气",
            "3 口",
            "第 2 行把气数成 3 口，漏了右边一路。",
            "再练（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "漏看气", "把第 2 行气数成 3 口", "先按四个方向逐点数")),
        )
        .unwrap();
        state::append_round_with_context(
            name,
            "数白棋一块的气",
            "2 口",
            "右边一路没数进去。",
            "再练（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "漏看气", "漏数右边一路", "标出四个方向的空点再数")),
        )
        .unwrap();
        state::append_round_with_context(
            name,
            "在棋盘上标出星位",
            "4D",
            "D4 写成 4D，行列反了。",
            "再练（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "坐标顺序", "把行列写反了", "先说列字母再写行号")),
        )
        .unwrap();
        state::append_round_with_context(
            name,
            "数清三块棋的气",
            "共 6 口",
            "这次四个方向都点到了。",
            "过（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "", "", "继续保持逐项数气")),
        )
        .unwrap();
        state::append_round_with_context(
            name,
            "再数右边一块棋的气",
            "3 口",
            "右边一路又漏了。",
            "再练（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "漏看气", "数气漏了右边一路", "先按四个方向逐点数")),
        )
        .unwrap();
    }

    #[test]
    fn context_one_liner_covers_empty_history_d2_rename_and_import() {
        let (_g, _d) = state::test_root("d3-context");
        state::ensure_direction("围棋", "下完一盘", &["数气".into(), "落子".into()]).unwrap();
        let empty = state::direction_context("围棋");
        assert!(!empty.has_history);
        assert!(empty.summary.contains("还没有记录"), "{}", empty.summary);
        assert!(empty.summary.contains("当前进度：进度 0/2"), "{}", empty.summary);
        assert_eq!(empty.current_item, "数气");

        // D2 结构化归因后，上次卡点来自最近一轮的错因/错点。
        state::append_round_with_context(
            "围棋",
            "数气",
            "3 口",
            "右边一路没数",
            "再练（本地判定 board-v1）",
            "board-v1",
            &[],
            Some(&attr("structured", "漏看气", "漏数右边一路", "先按四方向点")),
        )
        .unwrap();
        state::mark_item("围棋", 0, true);
        let ctx = state::direction_context("围棋");
        assert!(ctx.has_history);
        assert!(ctx.summary.contains("上次卡点：[漏看气] 漏数右边一路"), "{}", ctx.summary);
        assert!(ctx.summary.contains("当前进度：进度 1/2"), "{}", ctx.summary);
        assert!(ctx.summary.contains("当前：落子"), "{}", ctx.summary);
        assert_eq!(ctx.done, 1);
        assert_eq!(ctx.total, 2);

        // 重命名后上下文仍从 md 重新派生。
        state::rename_direction("围棋", "围棋进阶").unwrap();
        let renamed = state::direction_context("围棋进阶");
        assert!(renamed.summary.contains("上次卡点：[漏看气] 漏数右边一路"), "{}", renamed.summary);
        assert!(!state::direction_exists("围棋"));

        // 导出/导入后上下文保持（不依赖任何单独存储）。
        let entries = state::export_entries().unwrap();
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let _d_b = state::set_root_for_test("d3-context-dst");
        let parsed = crate::zipmini::read_zip(&bytes).unwrap();
        state::import_entries(&parsed).unwrap();
        let imported = state::direction_context("围棋进阶");
        assert_eq!(imported.summary, renamed.summary);
        // 旧日志只有 "- 哪里不对：" 时也能给出上次卡点。
        state::ensure_direction("旧方向", "旧目标", &["第一题".into()]).unwrap();
        let p = state::logs_dir().join("旧方向.md");
        state::atomic_write(
            &p,
            "# forge - 旧方向\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 第一题\n\n## 2026-01-01 10:00\n- 练的：第一题\n- 我做的：旧答\n- 哪里不对：旧评卡住了\n".as_bytes(),
        )
        .unwrap();
        let old = state::direction_context("旧方向");
        assert!(old.has_history);
        assert!(old.summary.contains("旧评卡住了"), "{}", old.summary);
    }

    #[test]
    fn local_report_sections_numbers_citations_and_overrides() {
        let (_g, d) = state::test_root("d3-report-local");
        seed_direction("围棋");
        // D2 错因本手改/移除也反映在报告聚合里，但轮次引用仍准确。
        state::rename_misconception("围棋", "坐标顺序", "漏看边界").unwrap();
        state::remove_misconception("围棋", "漏看边界").unwrap();

        let s = build_summary("围棋");
        assert_eq!(s.rounds_total, 5);
        assert_eq!((s.pass_count, s.retry_count, s.unknown_count), (1, 4, 0));
        assert_eq!(s.notebook.len(), 1);
        assert_eq!(s.notebook[0].tag, "漏看气");
        assert_eq!(s.notebook[0].count, 3);
        assert_eq!(s.notebook[0].rounds, vec![1, 2, 5]);
        assert_eq!(s.trend.label, "进步");
        assert!(!s.trend.insufficient);
        assert!(s.trend.detail.contains("第 1–2 轮"), "{}", s.trend.detail);
        assert!(s.trend.detail.contains("第 3–5 轮"), "{}", s.trend.detail);
        assert_eq!(s.verifiers[0].verifier, "board-v1");
        assert_eq!(s.verifiers[0].total, 5);
        assert!(s.suggestions.len() >= 1 && s.suggestions.len() <= 2);
        assert!(s.suggestions[0].contains("漏看气") && s.suggestions[0].contains("第 1 轮"), "{:?}", s.suggestions);

        let md = compose_markdown("围棋", &s, "2026-12-03 10:00", false, "未生成（未配置模型）", None);
        for needle in [
            "# 阶段复盘 · 围棋",
            "报告类型：本地统计版",
            "模型润色状态：未生成（未配置模型）",
            "## 一、做过的项与进度（本地统计版）",
            "进度：0/3",
            "当前：数方向",
            "## 二、反复出现的错因（本地统计版：错因本聚合）",
            "「漏看气」×3",
            "来源：第 1 轮、第 2 轮、第 5 轮",
            "## 三、判分结果与变化（本地统计版）",
            "共 5 轮；过 1 次 / 再练 4 次 / 无明确判定 0 次",
            "verifier board-v1：5 次",
            "判分变化：进步",
            "## 四、下一步建议（本地统计版）",
            "## 五、来源轮次（可核对）",
            "- 第 1 轮 · ",
            "题：数右边一块棋的气",
            "判定：再练（本地判定 board-v1）",
            "错因：[漏看气] 把第 2 行气数成 3 口",
            "第 3 轮 · ",
            "错因：无（结构化归因未发现明显误解）",
            "模型润色未生成（未生成（未配置模型））",
        ] {
            assert!(md.contains(needle), "missing `{}` in:\n{}", needle, md);
        }
        assert!(!md.contains("漏看边界"), "移除的标签不应出现在报告错因聚合里");
        // 旧 md 轮次块未被报告生成改动。
        let raw_before = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        let out = block_on(generate_report("围棋", &offline_provider(), &CancelToken::new())).unwrap();
        assert!(out.view.offline && out.view.degraded && !out.view.polished);
        assert_eq!(out.view.label, REPORT_TYPE_LOCAL);
        assert_eq!(out.view.error, "未生成（未配置模型）");
        let raw_after = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert_eq!(raw_before, raw_after, "生成报告不得改动每轮 md 日志");
        // trace stage=report 带 prompt_version/result/duration/tokens。
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: serde_json::Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "report");
        assert_eq!(last["result"], "degraded");
        assert_eq!(last["prompt_version"], llm::PROMPT_VERSION_REPORT);
        assert!(last["duration_ms"].is_u64());
        assert_eq!(last["tokens"], 0);
    }

    #[test]
    fn model_polish_success_labels_prompt_and_trace() {
        let (_g, d) = state::test_root("d3-report-model");
        seed_direction("围棋");
        let (base, rx) = mock_http(vec![(
            "200 OK",
            openai_ok("模型润色：从记录看，「漏看气」在第 1、2、5 轮反复出现；下一步先按第 1 轮提示的四方向逐点数，再练一题。"),
        )]);
        let p = online_provider(base);
        let out = block_on(generate_report("围棋", &p, &CancelToken::new())).unwrap();
        assert!(out.view.polished && !out.view.offline && !out.view.degraded);
        assert_eq!(out.view.label, REPORT_TYPE_POLISHED);
        assert_eq!(out.tokens, 41);
        assert!(out.view.markdown.contains("## 六、模型润色（模型补充，不改变以上统计与判定）"));
        assert!(out.view.markdown.contains("从记录看"));
        assert_eq!(out.view.path, state::report_path("围棋").unwrap().to_string_lossy().to_string());
        let req = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(req.contains("\"model\":\"quality\""), "报告润色应走质量档: {}", req);
        assert!(req.contains("「漏看气」×3"), "prompt 必须包含本地统计摘要");
        assert!(req.contains("第 1 轮、第 2 轮、第 5 轮"), "prompt 摘要带来源轮次");
        let body = req.split("\r\n\r\n").nth(1).unwrap_or(&req);
        assert!(!body.contains("sk-forge-e2e"), "密钥不能进 prompt 正文");
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: serde_json::Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "report");
        assert_eq!(last["result"], "ok");
        assert_eq!(last["tokens"], 41);
        assert_eq!(last["prompt_version"], llm::PROMPT_VERSION_REPORT);
        assert_eq!(last["model"], "quality");
        // 独立存储文件可被重新加载；每轮日志没变。
        let stored = load_report("围棋").unwrap();
        assert!(stored.polished && stored.label == REPORT_TYPE_POLISHED);
        assert_eq!(stored.markdown, out.view.markdown);
        let raw = std::fs::read_to_string(state::logs_dir().join("围棋.md")).unwrap();
        assert_eq!(raw.matches("## 地图").count(), 1);
        assert!(!raw.contains("阶段复盘"), "报告不得写入每轮日志");
    }

    #[test]
    fn model_polish_failure_invalid_and_offline_fall_back_with_clear_labels() {
        let (_g, d) = state::test_root("d3-report-fallback");
        seed_direction("围棋");
        // 1) HTTP 401 -> 本地统计版 + 模型调用失败标注，不冒充模型输出。
        let (base, _rx) = mock_http(vec![("401 Unauthorized", "{\"error\":\"bad key\"}".into())]);
        let p = online_provider(base);
        let out = block_on(generate_report("围棋", &p, &CancelToken::new())).unwrap();
        assert!(!out.view.polished && out.view.degraded && !out.view.offline);
        assert_eq!(out.view.label, REPORT_TYPE_LOCAL);
        assert!(out.view.error.contains("模型调用失败"), "{}", out.view.error);
        assert!(out.view.markdown.contains("模型润色未生成（未生成（模型调用失败"), "{}", out.view.markdown);
        assert!(!out.view.markdown.contains("模型补充"));

        // 2) 模型输出含新判定/不存在轮次 -> 校验拒绝并回退。
        assert!(validate_report_polish("你这次判定改为过。", &[1, 2, 5]).is_err());
        assert!(validate_report_polish("重新判定：你已通过。", &[1, 2, 5]).is_err());
        // 实机模型如实引用已有判定（“第 1 轮判定为再练”）不应被误杀。
        assert!(validate_report_polish("第 1 轮判定为再练，第 2 轮判定为过，先补第 1 轮的坐标。", &[1, 2, 5]).is_ok());
        assert!(validate_report_polish("参见第 99 轮。", &[1, 2, 5]).is_err());
        assert!(validate_report_polish("结合第 1 轮和第 5 轮，建议先逐项核对。", &[1, 2, 5]).is_ok());
        let (base2, _rx2) = mock_http(vec![(
            "200 OK",
            openai_ok("你已经做得很好了，参见第 99 轮。"),
        )]);
        let out2 = block_on(generate_report("围棋", &online_provider(base2), &CancelToken::new())).unwrap();
        assert!(!out2.view.polished && out2.view.degraded);
        assert!(out2.view.error.contains("未通过校验"), "{}", out2.view.error);
        assert!(!out2.view.markdown.contains("你已经做得很好了"), "不合格的模型输出不能进入报告");
        assert!(out2.view.markdown.contains("模型润色未生成"), "{}", out2.view.markdown);

        // 3) 空内容 -> 回退（空内容可重试，提供足够响应避免重试落到网络错误）。
        let empty_resp = openai_ok("   \n  ");
        let (base3, _rx3) = mock_http(vec![
            ("200 OK", empty_resp.clone()),
            ("200 OK", empty_resp.clone()),
            ("200 OK", empty_resp),
        ]);
        let out3 = block_on(generate_report("围棋", &online_provider(base3), &CancelToken::new())).unwrap();
        assert!(!out3.view.polished && out3.view.degraded);
        assert!(out3.view.error.contains("空内容"), "{}", out3.view.error);

        // trace 都记录 report degraded，且带 prompt_version。
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let evs: Vec<serde_json::Value> = trace
            .trim()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .filter(|v: &serde_json::Value| v["stage"] == "report")
            .collect();
        assert_eq!(evs.len(), 3);
        assert!(evs.iter().all(|e| e["result"] == "degraded" && e["prompt_version"] == llm::PROMPT_VERSION_REPORT));
        // 超长模型润色被截断在硬上限内，而不是无限写进报告。
        let long = "很长的润色内容".repeat(100);
        let cleaned = clean_report_polish(&long).unwrap();
        assert!(cleaned.chars().count() <= MAX_REPORT_POLISH_CHARS);
    }

    #[test]
    fn report_storage_roundtrip_regenerate_overwrite_export_and_rename_delete() {
        let (_g, _d) = state::test_root("d3-report-store");
        seed_direction("围棋");
        let p = offline_provider();
        let first = block_on(generate_report("围棋", &p, &CancelToken::new())).unwrap();
        let path = state::report_path("围棋").unwrap();
        assert!(path.exists());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first.view.markdown);
        // 重新生成：覆盖为最新一份，不追加/不保留旧章节。
        let second = block_on(generate_report("围棋", &p, &CancelToken::new())).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert_eq!(raw, second.view.markdown);
        assert_eq!(raw.matches("# 阶段复盘 · 围棋").count(), 1);
        assert_eq!(load_report("围棋").unwrap().markdown, raw);

        // 导出/导入包含报告（logs/reviews/...），而方向列表仍只看到方向。
        let entries = state::export_entries().unwrap();
        assert!(entries.iter().any(|(n, _)| n == "logs/reviews/围棋.md"), "{:?}", entries.iter().map(|(n, _)| n).collect::<Vec<_>>());
        let bytes = crate::zipmini::write_zip(&entries).unwrap();
        let _d_b = state::set_root_for_test("d3-report-store-dst");
        let parsed = crate::zipmini::read_zip(&bytes).unwrap();
        state::import_entries(&parsed).unwrap();
        assert_eq!(state::list_directions().len(), 1);
        let imported = load_report("围棋").unwrap();
        assert_eq!(imported.markdown, second.view.markdown);
        assert!(imported.offline && !imported.polished);

        // 重命名携带报告；删除方向同时删报告（当前 root 为导入后的目录）。
        let imported_path = state::report_path("围棋").unwrap();
        assert!(imported_path.exists());
        state::rename_direction("围棋", "围棋二").unwrap();
        assert!(load_report("围棋二").is_some());
        assert!(!imported_path.exists());
        assert!(state::list_directions().iter().all(|d| d.name == "围棋二"));
        state::delete_direction("围棋二").unwrap();
        assert!(load_report("围棋二").is_none());
    }

    #[test]
    fn old_compat_legacy_log_report_and_insufficient_trend() {
        let (_g, _d) = state::test_root("d3-report-legacy");
        state::ensure_direction("旧方向", "旧目标", &["旧题".into()]).unwrap();
        let p = state::logs_dir().join("旧方向.md");
        state::atomic_write(
            &p,
            "# forge - 旧方向\n\n目标：旧目标\n\n## 地图（草稿，随时改）\n- [ ] 旧题\n\n## 2026-01-01 10:00\n- 练的：旧题\n- 我做的：旧答\n- 哪里不对：旧评卡住了\n".as_bytes(),
        )
        .unwrap();
        let s = build_summary("旧方向");
        assert_eq!(s.rounds_total, 1);
        assert_eq!(s.unknown_count, 1);
        assert!(s.trend.insufficient && s.trend.label == "数据不足");
        let md = compose_markdown("旧方向", &s, "2026-12-03 10:00", false, "未生成（未配置模型）", None);
        assert!(md.contains("数据不足"), "{}", md);
        assert!(md.contains("归因：未记录"), "{}", md);
        assert!(md.contains("旧格式最近点评：旧评卡住了"), "{}", md);
        // 没有任何轮次的空方向也能出诚实的本地报告。
        state::ensure_direction("空方向", "空目标", &[]).unwrap();
        let out = block_on(generate_report("空方向", &offline_provider(), &CancelToken::new())).unwrap();
        assert!(out.view.markdown.contains("还没有逐轮记录"));
        assert!(out.view.markdown.contains("数据不足"));
        assert!(out.view.markdown.contains("先完成第一轮练习"));
    }
}
