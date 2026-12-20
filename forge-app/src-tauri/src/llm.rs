//! 三段提示词 + 一个 OpenAI 兼容的 chat/completions 客户端。
//! 没有 key、网络失败、模型返回不合规 JSON 时，一律走本地降级，绝不把错误抛给 UI。

use std::time::Duration;

use serde_json::{json, Value};

use crate::state;

pub struct Clarify {
    pub goal: String,
    pub reply: String,
    pub sections: Vec<String>,
    pub map: Vec<String>,
    pub suggested_name: String,
}

pub struct RoundSpec {
    pub look_html: String,
    pub task: String,
    pub control: serde_json::Value,
}

pub struct Judge {
    pub feedback: String,
    pub passed: bool,
}

pub fn enabled() -> bool {
    !state::settings().api_key.is_empty()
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

// ---------------------------------------------------------------- HTTP

/// 便宜档：clarify / make_round 走 s.model。
/// 返回 (choices[0].message.content, usage.total_tokens)。
async fn ask(prompt: &str, s: &state::Settings) -> Result<(String, u64), String> {
    ask_with_model(prompt, &s.model, s).await
}

/// 模型覆盖版：judge 走 s.quality_model（质量档），其他调用点仍用 ask。
async fn ask_with_model(
    prompt: &str,
    model: &str,
    s: &state::Settings,
) -> Result<(String, u64), String> {
    if s.api_key.is_empty() {
        return Err("未设置 API key".into());
    }
    let url = format!("{}/chat/completions", s.base_url.trim_end_matches('/'));
    let chosen = if model.trim().is_empty() {
        s.model.as_str()
    } else {
        model.trim()
    };
    let mut body = json!({
        "model": chosen,
        "messages": [{"role": "user", "content": prompt}]
    });
    // DeepSeek V4 默认带思考开销；教练三段都是短结构化输出，显式关掉思考换延迟。
    if s.base_url.contains("deepseek") {
        body["thinking"] = json!({"type": "disabled"});
    }
    let client = reqwest::Client::builder()
        // 给单次生成封顶：超时立刻走本地降级，不让 UI 无限等。
        // 45s 是实测留出的余量（曾压到 20s，把 27s 的真实调用误判成失败）。
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(url.as_str())
        .bearer_auth(&s.api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("模型返回 HTTP {}", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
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
        return Err("模型返回空内容".into());
    }
    Ok((content, tokens))
}

/// 连接自检：发一条极短的非流式请求，验证 base_url / key / model 真的可用。
/// 只带 OpenAI 兼容的最小契约（model + messages + stream），不依赖各家扩展参数。
pub async fn ping(s: &state::Settings) -> Result<(u64, String), String> {
    if s.api_key.is_empty() {
        return Err("还没填密钥".into());
    }
    let url = format!("{}/chat/completions", s.base_url.trim_end_matches('/'));
    let model = if s.model.trim().is_empty() {
        state::DEFAULT_MODEL
    } else {
        s.model.trim()
    };
    let body = json!({
        "model": model,
        "messages": [{"role": "user", "content": "只回复 OK，不要别的。"}],
        "stream": false
    });
    let started = std::time::Instant::now();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(url.as_str())
        .bearer_auth(&s.api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("连不上：{}", e))?;
    let ms = started.elapsed().as_millis() as u64;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {} · {}", status.as_u16(), short(text.trim(), 100)));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let reply = v
        .pointer("/choices/0/message/content")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Ok((ms, short(&reply, 30)))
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

fn short(s: &str, max: usize) -> String {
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

/// 板书文本（可见文本 + 原始 HTML/属性值）与 control 的 answer（转 A1–E5 后）、
/// options 做字面 + 相似度匹配；true 表示板书疑似露答案，必须丢弃。
fn leak_check(look_html: &str, control: &serde_json::Value) -> bool {
    if look_html.trim().is_empty() {
        return false;
    }
    let text = fold(&plain_text(look_html));
    let raw = fold(look_html);
    let mut needles = answer_needles(control, true);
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
    for n in needles {
        let f = fold(&n);
        let len = f.chars().count();
        // 单字敏感串（如选项「A」）在 HTML 属性里随处可见，跳过以免误伤。
        if len < 2 {
            continue;
        }
        if len <= 3 && (text.contains(f.as_str()) || raw.contains(f.as_str())) {
            return true;
        }
        if text.contains(f.as_str()) {
            return true;
        }
        if len >= 4 && (near_match(&f, &text) || near_match(&f, &raw)) {
            return true;
        }
    }
    false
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
                json!({"type": "choice", "options": options})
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

fn fallback_judge() -> Judge {
    Judge {
        feedback: String::new(),
        passed: false,
    }
}

// ---------------------------------------------------------------- 提示词

const CLARIFY_TPL: &str = "有人只给了一句模糊的方向：「__TEXT__」。
请把它翻译成一句可验收的结果：学完能做成什么、拿什么算做成了。禁止用「入门/进阶/精通/了解/掌握」这类等级词，也不要写成知识点或章节名。
顺带亮出这个方向常见的 3-5 个大分项（名词短语，不是任务）。
再给 6-8 件动词开头、今天就能动手做的具体任务，由易到难，覆盖这些分项，作为草稿地图；不要编号、不要解释、不要给答案。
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

__PERSONA__
__TASK_EXAMPLE__
只负责「今天这一件事 + 作答控件」这一段，不要产出板书。
1. task：今天就能动手做的一件具体小事，一句话（≤50 字），比上次稍难一点；不讲解、不给答案、不列清单。
2. control：只能从三种里挑最贴合该领域的：{\"type\":\"text\"}、{\"type\":\"board\",\"size\":5|9|13|19,\"stones\":[[r,c]],\"answer\":[[r,c],...],\"multi\":true|false}（棋盘类领域用，r/c 是 0 到 size-1 的行列下标，stones 是预置子，answer 是一个或多个点，multi 为 true 时可在棋盘上标多个点）、{\"type\":\"choice\",\"options\":[\"...\",\"...\",\"...\"]}。围棋/棋类方向优先用 board。凡题目要求「标出/圈出/摆出」多个位置的，必须用 board 且 multi:true，并把这些点写进 answer；板书段不画可交互棋盘，交互一律由 control 承担。
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字：
{\"task\":\"...\",\"control\":{...}}";

const JUDGE_TPL: &str = "他想练「__GOAL__」。这次练的是：__TASK__
他做的：
__DID__
最近的记录：
__RECENT__

__PERSONA__
__FEEDBACK_EXAMPLE__
请只说三句：哪里不对（具体到他写的某一处）、下次注意什么（一句）、和上次比（一句）。
最后单独一行只写「过」或「再练」。";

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
    render(
        TASK_TPL,
        &[
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RECENT__", recent),
            ("__TASK_EXAMPLE__", EXAMPLE_TASK),
        ],
    )
}

fn prompt_judge(goal: &str, task: &str, did: &str, recent: &str) -> String {
    render(
        JUDGE_TPL,
        &[
            ("__GOAL__", goal),
            ("__TASK__", task),
            ("__DID__", did),
            ("__RECENT__", recent),
            ("__FEEDBACK_EXAMPLE__", EXAMPLE_FEEDBACK),
        ],
    )
}

// ---------------------------------------------------------------- 三个入口

pub async fn clarify(text: &str, s: &state::Settings) -> Result<(Clarify, u64), String> {
    let (content, tokens) = match ask(&prompt_clarify(text), s).await {
        Ok(v) => {
            state::trace("clarify", true, v.1, "真实调用成功（便宜档）");
            v
        }
        Err(e) => {
            state::trace("clarify", false, 0, &format!("降级：{}", e));
            return Ok((fallback_clarify(text), 0));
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
    if c.is_none() {
        state::trace("clarify", false, tokens, "模型 JSON/schema 失败，降级");
    }
    Ok((c.unwrap_or_else(|| fallback_clarify(text)), tokens))
}

pub async fn make_round(
    goal: &str,
    item: &str,
    recent: &str,
    s: &state::Settings,
) -> Result<(RoundSpec, u64), String> {
    let mut tokens = 0u64;

    // 板书段与题目段本就互不传参（板书段看不到答案）：既然没有依赖就并发，
    // 不串行等两次 5-10 秒的 HTTP。慢的一段决定整体耗时，另一段免费搭车。
    let look_prompt = prompt_look(goal, item);
    let task_prompt = prompt_task(goal, item, recent);
    let (look_res, task_res) = tokio::join!(ask(&look_prompt, s), ask(&task_prompt, s));

    let mut look_html = match look_res {
        Ok((content, t)) => {
            tokens = tokens.saturating_add(t);
            let got = json_object(&content).and_then(|v| {
                let x = get_str(&v, "look_html");
                if x.is_empty() { None } else { Some(x) }
            });
            match got {
                Some(x) => {
                    state::trace("round.look", true, t, "板书段真实调用成功（便宜档）");
                    x
                }
                None => {
                    state::trace("round.look", false, t, "板书段 JSON/schema 失败，本段降级");
                    fallback_html()
                }
            }
        }
        Err(e) => {
            state::trace("round.look", false, 0, &format!("板书段降级：{}", e));
            fallback_html()
        }
    };

    // 题目段：失败只降级这一段，板书段真实结果照常保留。
    let (task, control) = match task_res {
        Ok((content, t)) => {
            tokens = tokens.saturating_add(t);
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
                Some(v) => {
                    state::trace("round.task", true, t, "题目段真实调用成功（便宜档）");
                    v
                }
                None => {
                    state::trace("round.task", false, t, "题目段 JSON/schema 失败，本段降级");
                    let fb = fallback_round(goal, item);
                    (fb.task, fb.control)
                }
            }
        }
        Err(e) => {
            state::trace("round.task", false, 0, &format!("题目段降级：{}", e));
            let fb = fallback_round(goal, item);
            (fb.task, fb.control)
        }
    };

    if leak_check(&look_html, &control) {
        state::trace(
            "leak_check",
            false,
            tokens,
            "告警：板书命中答案/选项，丢弃板书并改用 fallback_html",
        );
        look_html = fallback_html();
    }

    Ok((RoundSpec { look_html, task, control }, tokens))
}

pub async fn judge(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    s: &state::Settings,
) -> Result<(Judge, u64), String> {
    let (content, tokens) = match ask_with_model(
        &prompt_judge(goal, task, did, recent),
        &s.quality_model,
        s,
    )
    .await
    {
        Ok(v) => {
            state::trace("judge", true, v.1, "真实调用成功（质量档）");
            v
        }
        Err(e) => {
            state::trace("judge", false, 0, &format!("降级：{}", e));
            return Ok((fallback_judge(), 0));
        }
    };
    if content.trim().is_empty() {
        state::trace("judge", false, tokens, "模型返回空内容，降级");
        return Ok((fallback_judge(), 0));
    }

    // 少数模型会自作主张返回 JSON，也收一下。
    let body = json_object(&content)
        .and_then(|v| {
            let fb = get_str(&v, "feedback");
            if fb.is_empty() {
                return None;
            }
            let passed = v.get("passed").and_then(|x| x.as_bool()).unwrap_or_else(|| {
                let last = fb.lines().last().unwrap_or("").trim();
                last == "过" || (last.ends_with("过") && !last.ends_with("再练"))
            });
            Some((fb, passed))
        })
        .unwrap_or((content.clone(), false));

    let (raw, mut passed) = body;
    let mut lines: Vec<&str> = raw.lines().collect();
    if let Some(last) = lines.last() {
        let last = last.trim();
        if last == "过" || last == "再练" {
            passed = last == "过";
            lines.pop();
        } else if last.ends_with("过") && !last.ends_with("再练") {
            passed = true;
        }
    }
    let feedback = lines.join("\n").trim().to_string();
    if feedback.is_empty() {
        state::trace("judge", false, tokens, "点评为空，降级为自评");
        return Ok((fallback_judge(), 0));
    }
    Ok((Judge { feedback, passed }, tokens))
}

// ---------------------------------------------------------------- golden set 回归评测

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::async_runtime::block_on;

    fn empty_settings() -> state::Settings {
        state::Settings {
            api_key: String::new(),
            base_url: "https://api.openai.com/v1".into(),
            model: "cheap".into(),
            quality_model: "quality".into(),
            active: String::new(),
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
            prompt_judge("能下完一盘", "数清气", "C3", ""),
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
        assert!(!task.contains("look_html"));
        assert!(prompts[3].contains(EXAMPLE_FEEDBACK));
    }

    // ---- DeepSeek 接入契约：起一个最小的 OpenAI 兼容本地端点，验证真实 HTTP 调用 ----
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    fn mock_deepseek(response: String, status: &str) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let status = status.to_string();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf: Vec<u8> = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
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
        });
        (format!("http://127.0.0.1:{}", port), rx)
    }

    fn settings_for(base: String) -> state::Settings {
        state::Settings {
            api_key: "sk-forge-e2e".into(),
            base_url: base,
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::QUALITY_MODEL_HINT.into(),
            active: String::new(),
        }
    }

    #[test]
    fn deepseek_contract_is_a_real_http_call() {
        let inner = json!({
            "suggested_name": "围棋",
            "goal": "能独立下完一盘棋并说清依据",
            "reply": "先按能独立下完一盘来练。",
            "sections": ["气", "死活"],
            "map": ["数清一块棋的气", "在棋盘上落一子", "复盘这一手"]
        })
        .to_string();
        let response = json!({
            "choices": [{"message": {"content": inner}}],
            "usage": {"total_tokens": 42}
        })
        .to_string();
        let (base, rx) = mock_deepseek(response, "200 OK");
        let s = settings_for(base);
        let (c, tokens) = block_on(clarify("想学围棋", &s)).unwrap();

        // 不是降级内容，而是解析自模型返回；token 记账也来自响应。
        assert_eq!(c.goal, "能独立下完一盘棋并说清依据");
        assert_eq!(c.map.len(), 3);
        assert_eq!(tokens, 42);

        let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(req.starts_with("POST /chat/completions HTTP/1.1"), "请求行: {}", req.lines().next().unwrap_or(""));
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-forge-e2e"), "缺少 Bearer 鉴权");
        assert!(req.contains("\"model\":\"deepseek-flash\""), "body: {}", req);
        assert!(req.contains("\"messages\""), "body: {}", req);
    }

    #[test]
    fn deepseek_ping_and_failure_matrix() {
        let response = json!({
            "choices": [{"message": {"content": "OK"}}],
            "usage": {"total_tokens": 3}
        })
        .to_string();
        let (base, rx) = mock_deepseek(response, "200 OK");
        let s = settings_for(base);
        let (_, reply) = block_on(ping(&s)).unwrap();
        assert_eq!(reply, "OK");
        let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(req.contains("\"stream\":false"), "ping 应为最小契约: {}", req);
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-forge-e2e"));

        let mut no_key = s.clone();
        no_key.api_key.clear();
        assert!(block_on(ping(&no_key)).is_err(), "无密钥应直接报错");

        let (bad_base, _) = mock_deepseek("{\"error\":\"invalid key\"}".into(), "401 Unauthorized");
        let mut bad = s.clone();
        bad.base_url = bad_base;
        let e = block_on(ping(&bad)).unwrap_err();
        assert!(e.starts_with("HTTP 401"), "{}", e);

        // 端点挂了仍走本地降级，一轮照常可用。
        let mut down = s.clone();
        down.base_url = "http://127.0.0.1:1".into();
        let (c, t) = block_on(clarify("想学围棋", &down)).unwrap();
        assert_eq!(t, 0);
        assert!(c.map.len() >= 6 && !c.goal.is_empty());
    }

    #[test]
    fn deepseek_defaults_match_official_docs() {
        assert_eq!(state::DEFAULT_BASE_URL, "https://api.deepseek.com");
        assert_eq!(state::DEFAULT_MODEL, "deepseek-flash");
        assert_eq!(state::QUALITY_MODEL_HINT, "deepseek-v4-pro");
        // 拼接出的端点正是官方 /chat/completions。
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
        let s = state::Settings {
            api_key: key,
            base_url: state::DEFAULT_BASE_URL.into(),
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::DEFAULT_MODEL.into(),
            active: String::new(),
        };
        let (ms, reply) = block_on(ping(&s)).expect("ping 应能连通 DeepSeek");
        assert!(!reply.is_empty());
        println!("ping: {}ms, reply={}", ms, reply);

        let (c, t) = block_on(clarify("想学围棋", &s)).unwrap();
        assert!(t > 0, "真实调用必须记账 token");
        assert!(!c.goal.is_empty() && c.map.len() >= 6);
        assert_ne!(c.goal, "能独立把「想学围棋」里最常见的一件事做成", "仍是离线降级译文");
        println!("clarify: goal={}, map[0]={}", c.goal, c.map[0]);

        let (r, t2) = block_on(make_round(&c.goal, &c.map[0], "", &s)).unwrap();
        assert!(t2 > 0, "板书段/题目段必须真实调用");
        assert!(!r.look_html.is_empty());
        assert!(!r.look_html.contains("下图是这一轮的顺序"), "板书被 leak_check 换成了降级模板");
        assert!(!r.task.is_empty());
        println!("round: task={}, look_len={}", r.task, r.look_html.len());
    }

    #[test]
    fn golden_offline_fallbacks_are_usable() {
        let s = empty_settings();
        let (c, t) = block_on(clarify("想学围棋", &s)).unwrap();
        assert_eq!(t, 0);
        assert!(!c.goal.is_empty() && !c.reply.is_empty() && !c.sections.is_empty());
        assert!(c.map.len() >= 6 && !c.suggested_name.is_empty());

        let (r, t2) = block_on(make_round(&c.goal, &c.map[0], "", &s)).unwrap();
        assert_eq!(t2, 0);
        assert!(!r.look_html.is_empty() && !r.task.is_empty());
        assert!(matches!(
            r.control.get("type").and_then(|x| x.as_str()),
            Some("text") | Some("choice") | Some("board")
        ));
        assert!(!leak_check(&r.look_html, &r.control));

        let (j, t3) = block_on(judge(&c.goal, &r.task, "C3", "", &s)).unwrap();
        assert_eq!(t3, 0);
        assert!(j.feedback.is_empty() && !j.passed);
    }
}
