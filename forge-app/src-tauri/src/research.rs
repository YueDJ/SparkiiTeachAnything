//! Lightweight honest web research for the Conductor plan stage.
//!
//! Uses the public Wikipedia search/extract API (no API key, stable JSON). Network failures,
//! timeouts and cancellations never fail the plan: they fall back to model knowledge with a
//! calm, honest status string and empty fetched sources. Only actually fetched pages are
//! reported as `network_used = true`; citations are never invented here.

use crate::cancel::CancelToken;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const USER_AGENT: &str = "SparkyLearnAnything/0.1 (educational research; contact via GitHub)";
const HTTP_TIMEOUT: Duration = Duration::from_secs(6);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(14);
const MAX_SOURCES: usize = 2;
const MAX_EXTRACT_CHARS: usize = 650;

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct WebSource {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub extract: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct WebResearch {
    #[serde(default)]
    pub network_used: bool,
    #[serde(default)]
    pub sources: Vec<WebSource>,
    #[serde(default)]
    pub note: String,
}

impl WebResearch {
    pub fn model_fallback(note: &str) -> Self {
        WebResearch {
            network_used: false,
            sources: Vec::new(),
            note: if note.trim().is_empty() {
                "已基于模型知识整理（未联网检索）".to_string()
            } else {
                note.trim().to_string()
            },
        }
    }
}

/// Fetch up to two reliable Wikipedia extracts for the learning direction/goal.
/// Always resolves (never returns Err): no-network becomes an honest model-knowledge fallback.
pub async fn fetch_web_research(goal: &str, direction: &str, token: &CancelToken) -> WebResearch {
    if token.is_cancelled() {
        return WebResearch::model_fallback("已取消联网检索，将基于模型知识整理计划");
    }
    match tokio::time::timeout(
        TOTAL_TIMEOUT,
        fetch_inner(goal, direction, token),
    )
    .await
    {
        Ok(r) => r,
        Err(_) => WebResearch::model_fallback("联网检索超时，已基于模型知识生成计划（未联网检索）"),
    }
}

async fn fetch_inner(goal: &str, direction: &str, token: &CancelToken) -> WebResearch {
    let client = match reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
    {
        Ok(c) => c,
        Err(_) => return WebResearch::model_fallback("已基于模型知识整理（未联网检索）"),
    };
    let query = research_query(goal, direction);
    if query.is_empty() {
        return WebResearch::model_fallback("已基于模型知识整理（未联网检索）");
    }
    for lang in ["zh", "en"] {
        if token.is_cancelled() {
            return WebResearch::model_fallback("已取消联网检索，将基于模型知识整理计划");
        }
        let titles = match search_titles(&client, lang, &query).await {
            Ok(t) if !t.is_empty() => t,
            _ => continue,
        };
        let picked: Vec<String> = titles.into_iter().take(MAX_SOURCES).collect();
        let extracts: Vec<String> = if picked.len() >= 2 {
            let (a, b) = tokio::join!(
                fetch_extract(&client, lang, &picked[0]),
                fetch_extract(&client, lang, &picked[1])
            );
            vec![a.unwrap_or_default(), b.unwrap_or_default()]
        } else if picked.len() == 1 {
            vec![fetch_extract(&client, lang, &picked[0]).await.unwrap_or_default()]
        } else {
            Vec::new()
        };
        let mut sources = Vec::new();
        for (title, raw_extract) in picked.into_iter().zip(extracts.into_iter()) {
            if token.is_cancelled() {
                return WebResearch::model_fallback("已取消联网检索，将基于模型知识整理计划");
            }
            let extract = clean_extract(&raw_extract, MAX_EXTRACT_CHARS);
            if extract.is_empty() {
                continue;
            }
            let url = page_url(lang, &title);
            sources.push(WebSource {
                title,
                url,
                extract,
            });
        }
        if !sources.is_empty() {
            return WebResearch {
                network_used: true,
                note: format!("已抓取 {} 个维基百科来源", sources.len()),
                sources,
            };
        }
    }
    WebResearch::model_fallback("联网检索暂不可用，已基于模型知识生成计划（未联网检索）")
}

fn research_query(goal: &str, direction: &str) -> String {
    let d = direction.trim();
    let g = goal.trim();
    if !d.is_empty() && d.chars().count() <= 32 {
        d.to_string()
    } else if !g.is_empty() && g.chars().count() <= 32 {
        g.to_string()
    } else if !d.is_empty() {
        d.chars().take(24).collect()
    } else {
        g.chars().take(24).collect()
    }
}

fn api_base(lang: &str) -> String {
    format!("https://{}.wikipedia.org/w/api.php", lang)
}

fn search_url(lang: &str, query: &str) -> String {
    format!(
        "{}?action=query&list=search&srsearch={}&srlimit=4&format=json&utf8=1",
        api_base(lang),
        encode_component(query)
    )
}

fn extract_url(lang: &str, title: &str) -> String {
    format!(
        "{}?action=query&prop=extracts&explaintext=1&exintro=1&redirects=1&titles={}&format=json&utf8=1",
        api_base(lang),
        encode_component(title)
    )
}

fn page_url(lang: &str, title: &str) -> String {
    format!(
        "https://{}.wikipedia.org/wiki/{}",
        lang,
        encode_component(&title.replace(' ', "_"))
    )
}

async fn search_titles(client: &reqwest::Client, lang: &str, query: &str) -> Result<Vec<String>, String> {
    let resp = client
        .get(search_url(lang, query))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("检索请求失败：{}", e))?;
    if !resp.status().is_success() {
        return Err(format!("检索 HTTP {}", resp.status().as_u16()));
    }
    let v: Value = resp.json().await.map_err(|e| format!("检索响应解析失败：{}", e))?;
    Ok(parse_search_titles(&v))
}

async fn fetch_extract(client: &reqwest::Client, lang: &str, title: &str) -> Result<String, String> {
    let resp = client
        .get(extract_url(lang, title))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("摘要请求失败：{}", e))?;
    if !resp.status().is_success() {
        return Err(format!("摘要 HTTP {}", resp.status().as_u16()));
    }
    let v: Value = resp.json().await.map_err(|e| format!("摘要响应解析失败：{}", e))?;
    parse_extract(&v).ok_or_else(|| "摘要为空".to_string())
}

pub fn parse_search_titles(v: &Value) -> Vec<String> {
    let arr = match v.pointer("/query/search").and_then(|x| x.as_array()) {
        Some(a) => a,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for item in arr {
        let title = item
            .get("title")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let low = title.to_lowercase();
        if low.contains("消歧义") || low.contains("disambiguation") {
            continue;
        }
        if !out.contains(&title) {
            out.push(title);
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn parse_extract(v: &Value) -> Option<String> {
    let pages = v.pointer("/query/pages").and_then(|x| x.as_object())?;
    for page in pages.values() {
        if let Some(ext) = page.get("extract").and_then(|x| x.as_str()) {
            if !ext.trim().is_empty() {
                return Some(ext.to_string());
            }
        }
    }
    None
}

pub fn clean_extract(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = collapsed.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.chars().count() <= max_chars {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// RFC 3986 percent-encoding for query/path components (UTF-8 bytes, unreserved kept).
pub fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        let keep = b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn url_encoding_handles_chinese_and_spaces() {
        assert_eq!(encode_component("Go (game)"), "Go%20%28game%29");
        let zh = encode_component("围棋");
        assert_eq!(zh, "%E5%9B%B4%E6%A3%8B");
        assert_eq!(
            page_url("zh", "电子 电路"),
            "https://zh.wikipedia.org/wiki/%E7%94%B5%E5%AD%90_%E7%94%B5%E8%B7%AF"
        );
        assert!(search_url("zh", "围棋").starts_with("https://zh.wikipedia.org/w/api.php?"));
    }

    #[test]
    fn search_and_extract_parsers_are_defensive() {
        let search = json!({"query":{"search":[
            {"title":"围棋"},
            {"title":"围棋 (消歧义)"},
            {"title":"Go (game)"},
            {"title":"围棋"}
        ]}});
        assert_eq!(parse_search_titles(&search), vec!["围棋".to_string(), "Go (game)".to_string()]);
        assert!(parse_search_titles(&json!({})).is_empty());

        let extract = json!({"query":{"pages":{"123":{"extract":"围棋是一种策略棋类游戏。\n\n起源于中国。"}}}});
        let got = parse_extract(&extract).unwrap();
        assert_eq!(clean_extract(&got, 100), "围棋是一种策略棋类游戏。 起源于中国。");
        assert!(parse_extract(&json!({"query":{"pages":{"1":{}}}})).is_none());
    }

    #[test]
    fn fallback_is_honest_and_never_scary() {
        let r = WebResearch::model_fallback("联网检索超时，已基于模型知识生成计划（未联网检索）");
        assert!(!r.network_used);
        assert!(r.sources.is_empty());
        assert!(r.note.contains("模型知识"));
        assert!(!r.note.contains("没有抓取到"));
        assert!(!r.note.contains("失败"));
    }
}
