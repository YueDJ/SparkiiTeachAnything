//! Universal ArtboardDoc contract: normalize, validate, deterministic render-check,
//! legacy migration and safe degraded fallback.
//!
//! The renderer (frontend/artboard.js) only knows generic primitives. This module
//! deliberately contains NO per-domain branches: all domain semantics come from
//! the model inside the typed document and are checked by generic invariants.

use serde_json::{json, Value};

pub const SCHEMA_VERSION: &str = "artboard-1";
pub const PROMPT_VERSION_ROUND: &str = "artboard-v1";
pub const PROMPT_VERSION_REPAIR: &str = "artboard-repair-v1";
pub const PROMPT_VERSION_CRITIC: &str = "critic-v1";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DocIssue {
    pub code: String,
    pub message: String,
}

impl DocIssue {
    fn new(code: &str, message: impl Into<String>) -> Self {
        DocIssue {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct RenderCheck {
    pub ok: bool,
    pub issues: Vec<String>,
    pub summary: Value,
}

// ---------------------------------------------------------------- small helpers

fn as_obj(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    v.as_object()
}

fn get_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

fn get_u64(v: &Value, keys: &[&str]) -> Option<u64> {
    for k in keys {
        if let Some(n) = v.get(*k).and_then(|x| x.as_u64()) {
            return Some(n);
        }
        if let Some(n) = v.get(*k).and_then(|x| x.as_i64()) {
            if n >= 0 {
                return Some(n as u64);
            }
        }
        // Models frequently round-trip integers as 276.0 after reading repair JSON.
        if let Some(n) = v.get(*k).and_then(|x| x.as_f64()) {
            if n.is_finite() && n >= 0.0 {
                return Some(n.round() as u64);
            }
        }
        if let Some(n) = v.get(*k).and_then(|x| x.as_str()) {
            if let Ok(parsed) = n.trim().parse::<f64>() {
                if parsed.is_finite() && parsed >= 0.0 {
                    return Some(parsed.round() as u64);
                }
            }
        }
    }
    None
}

fn get_bool(v: &Value, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(b) = v.get(*k).and_then(|x| x.as_bool()) {
            return Some(b);
        }
    }
    None
}

fn string_list(v: &Value, keys: &[&str]) -> Vec<String> {
    for k in keys {
        if let Some(a) = v.get(*k).and_then(|x| x.as_array()) {
            return a
                .iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(|s| s.trim().to_string())
                        .or_else(|| x.as_number().map(|n| n.to_string()))
                })
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn text_items(v: &Value, keys: &[&str]) -> Vec<String> {
    for k in keys {
        if let Some(a) = v.get(*k).and_then(|x| x.as_array()) {
            let out: Vec<String> = a
                .iter()
                .filter_map(|x| {
                    if let Some(s) = x.as_str() {
                        Some(s.trim().to_string())
                    } else if let Some(n) = x.as_number() {
                        Some(n.to_string())
                    } else if let Some(o) = x.as_object() {
                        let s = get_str(x, &["text", "label", "name", "value", "title", "id"]);
                        if s.is_empty() { None } else { Some(s) }
                    } else {
                        let _ = x;
                        None
                    }
                })
                .filter(|s| !s.is_empty())
                .collect();
            return out;
        }
    }
    Vec::new()
}

pub fn short(s: &str, max: usize) -> String {
    let t = s.trim();
    let out: String = t.chars().take(max).collect();
    if t.chars().count() > max {
        format!("{}…", out)
    } else {
        out
    }
}

pub fn normalize_color(raw: &str) -> String {
    let t = raw.trim();
    let low = t.to_ascii_lowercase();
    let mapped = match low.as_str() {
        "black" | "ink" | "黑" | "黑子" | "黑棋" | "黑方" => "#1B2026",
        "white" | "chalk" | "白" | "白子" | "白棋" | "白方" => "#F5F7F8",
        "red" | "红" | "红方" | "红子" => "#C94C43",
        "blue" | "蓝" | "蓝方" => "#5C8FBF",
        "green" | "绿" => "#6FAF86",
        "yellow" | "黄" => "#D9B44A",
        "orange" | "橙" | "warm" => "#E8A15D",
        "purple" | "紫" => "#9280C4",
        "cyan" | "teal" | "青" => "#5FAFBD",
        "brown" | "棕" | "木" => "#9A6B4A",
        "gray" | "grey" | "灰" => "#8A94A0",
        "gold" | "金" => "#D8B15C",
        "silver" | "银" => "#C9D2D9",
        "transparent" | "none" => "transparent",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    if let Some(hex) = t.strip_prefix('#') {
        let ok = (hex.len() == 3 || hex.len() == 6) && hex.chars().all(|c| c.is_ascii_hexdigit());
        if ok {
            return if hex.len() == 3 {
                format!(
                    "#{}{}{}{}{}{}",
                    &hex[0..1], &hex[0..1], &hex[1..2], &hex[1..2], &hex[2..3], &hex[2..3]
                )
                .to_ascii_uppercase()
            } else {
                format!("#{}", hex).to_ascii_uppercase()
            };
        }
    }
    "#8A94A0".to_string()
}

fn is_valid_color(c: &str) -> bool {
    if c == "transparent" {
        return true;
    }
    let h = c.strip_prefix('#').unwrap_or("");
    (h.len() == 6 || h.len() == 3) && h.chars().all(|c| c.is_ascii_hexdigit())
}

fn color_luminance(c: &str) -> f64 {
    let h = c.strip_prefix('#').unwrap_or("");
    let full = if h.len() == 3 {
        format!("{0}{0}{1}{1}{2}{2}", &h[0..1], &h[1..2], &h[2..3])
    } else {
        h.to_string()
    };
    if full.len() < 6 {
        return 0.5;
    }
    let r = u8::from_str_radix(&full[0..2], 16).unwrap_or(128) as f64 / 255.0;
    let g = u8::from_str_radix(&full[2..4], 16).unwrap_or(128) as f64 / 255.0;
    let b = u8::from_str_radix(&full[4..6], 16).unwrap_or(128) as f64 / 255.0;
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Contrasting text color for glyphs drawn on a piece/background.
pub fn contrast_ink(color: &str) -> &'static str {
    if color_luminance(color) > 0.58 {
        "#1B2026"
    } else {
        "#F5F7F8"
    }
}

// ---------------------------------------------------------------- SVG normalization

fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let h = hay.get(from..)?;
    h.to_ascii_lowercase().find(&needle.to_ascii_lowercase()).map(|i| from + i)
}

fn strip_block(src: &str, open: &str, close: &str) -> String {
    let mut out = src.to_string();
    let mut guard = 0;
    while let Some(a) = find_ci(&out, open, 0) {
        guard += 1;
        if guard > 64 {
            break;
        }
        let after = a + open.len();
        let b = find_ci(&out, close, after).map(|i| i + close.len()).unwrap_or(out.len());
        out.replace_range(a..b.min(out.len()), "");
    }
    out
}

fn ensure_tag_attr(tag: &str, attr: &str, value: &str) -> String {
    let low = tag.to_ascii_lowercase();
    if low.contains(&format!("{}=", attr.to_ascii_lowercase())) {
        return tag.to_string();
    }
    // insert before trailing '>' or '/>'
    let insert_at = if tag.ends_with("/>") {
        tag.len() - 2
    } else if tag.ends_with('>') {
        tag.len() - 1
    } else {
        tag.len()
    };
    let mut out = String::with_capacity(tag.len() + attr.len() + value.len() + 4);
    out.push_str(&tag[..insert_at]);
    out.push(' ');
    out.push_str(attr);
    out.push_str("=\"");
    out.push_str(value);
    out.push('"');
    out.push_str(&tag[insert_at..]);
    out
}

fn sanitize_svg_tag(tag: &str) -> String {
    // tag includes <...>
    let trimmed = tag.trim();
    if !trimmed.starts_with('<') || !trimmed.ends_with('>') {
        return tag.to_string();
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    if inner.starts_with('!') || inner.starts_with('?') || inner.starts_with('/') {
        return tag.to_string();
    }
    let self_close = inner.trim_end().ends_with('/');
    let body = inner.trim_end().trim_end_matches('/').trim();
    let mut name_end = 0usize;
    for (i, c) in body.char_indices() {
        if c.is_whitespace() {
            name_end = i;
            break;
        }
    }
    if name_end == 0 {
        name_end = body.len();
    }
    let name = body[..name_end].to_string();
    let low_name = name.to_ascii_lowercase();

    // parse attributes (name="value" / name='value' / name=value / bare)
    let mut attrs: Vec<(String, Option<String>)> = Vec::new();
    let rest = &body[name_end..];
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            i += 1;
        }
        let aname: String = chars[start..i].iter().collect();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut aval: Option<String> = None;
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let q = chars[i];
                i += 1;
                let vs = i;
                while i < chars.len() && chars[i] != q {
                    i += 1;
                }
                aval = Some(chars[vs..i].iter().collect());
                if i < chars.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                aval = Some(chars[vs..i].iter().collect());
            }
        }
        if !aname.is_empty() {
            attrs.push((aname, aval));
        }
    }

    let mut kept: Vec<(String, Option<String>)> = Vec::new();
    for (an, av) in attrs {
        let an_low = an.to_ascii_lowercase();
        if an_low.starts_with("on") {
            continue;
        }
        if an_low == "href" || an_low == "xlink:href" || an_low == "src" {
            if let Some(v) = av.as_ref() {
                let lv = v.trim().to_ascii_lowercase();
                if lv.starts_with("http:") || lv.starts_with("https:") || lv.starts_with("javascript:") {
                    continue;
                }
            }
        }
        if an_low == "style" {
            if let Some(v) = av.as_ref() {
                let lv = v.to_ascii_lowercase();
                if lv.contains("url(") || lv.contains("@import") || lv.contains("expression(") {
                    continue;
                }
            }
        }
        kept.push((an, av));
    }

    // Open/any path without explicit fill defaults to black in SVG rendering: force fill="none".
    if low_name == "path" && !kept.iter().any(|(n, _)| n.eq_ignore_ascii_case("fill")) {
        kept.push(("fill".into(), Some("none".into())));
    }

    // Some models emit bare color tokens; normalize common semantic colors on shapes.
    let mut out = String::new();
    out.push('<');
    out.push_str(&name);
    for (an, av) in kept {
        out.push(' ');
        out.push_str(&an);
        if let Some(v) = av {
            let v2 = if matches!(
                an.to_ascii_lowercase().as_str(),
                "fill" | "stroke" | "stop-color" | "color"
            ) && v.trim() != "none"
                && v.trim() != "currentColor"
                && !v.trim().starts_with("url(")
            {
                normalize_color(&v)
            } else {
                v
            };
            out.push_str("=\"");
            out.push_str(&v2.replace('"', "&quot;"));
            out.push('"');
        }
    }
    if self_close {
        out.push_str("/>");
    } else {
        out.push('>');
    }
    out
}

pub fn normalize_svg(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if let Some(a) = find_ci(&s, "<svg", 0) {
        if a > 0 {
            s = s[a..].to_string();
        }
    }
    if let Some(b) = s.to_ascii_lowercase().rfind("</svg>") {
        s.truncate(b + 6);
    }
    s = strip_block(&s, "<script", "</script>");
    s = strip_block(&s, "<foreignobject", "</foreignobject>");
    s = strip_block(&s, "<style", "</style>");
    s = strip_block(&s, "<iframe", "</iframe>");
    s = strip_block(&s, "<form", "</form>");

    let mut out = String::with_capacity(s.len() + 32);
    let mut i = 0usize;
    while i < s.len() {
        let Some(rel) = s[i..].find('<') else {
            out.push_str(&s[i..]);
            break;
        };
        let lt = i + rel;
        out.push_str(&s[i..lt]);
        let Some(gt_rel) = s[lt..].find('>') else {
            out.push_str(&s[lt..]);
            break;
        };
        let gt = lt + gt_rel + 1;
        let tag = &s[lt..gt];
        out.push_str(&sanitize_svg_tag(tag));
        i = gt;
    }

    // Ensure viewBox on root svg when possible.
    if let Some(a) = find_ci(&out, "<svg", 0) {
        if let Some(gt_rel) = out[a..].find('>') {
            let gt = a + gt_rel + 1;
            let tag = &out[a..gt];
            let low = tag.to_ascii_lowercase();
            if !low.contains("viewbox=") {
                let mut fixed = tag.to_string();
                let w = attr_number(tag, "width");
                let h = attr_number(tag, "height");
                if let (Some(w), Some(h)) = (w, h) {
                    fixed = ensure_tag_attr(&fixed, "viewBox", &format!("0 0 {} {}", w, h));
                    out.replace_range(a..gt, &fixed);
                }
            }
        }
    }
    out
}

fn attr_number(tag: &str, attr: &str) -> Option<f64> {
    let low = tag.to_ascii_lowercase();
    let key = format!("{}=", attr.to_ascii_lowercase());
    let pos = low.find(&key)?;
    let rest = &tag[pos + key.len()..];
    let rest = rest.trim_start_matches(['"', '\'']);
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    num.parse::<f64>().ok().filter(|x| *x > 0.0)
}

fn svg_viewbox_ok(svg: &str) -> bool {
    let Some(a) = find_ci(svg, "<svg", 0) else {
        return false;
    };
    let Some(gt) = svg[a..].find('>') else {
        return false;
    };
    let tag = &svg[a..a + gt + 1];
    let low = tag.to_ascii_lowercase();
    let Some(pos) = low.find("viewbox=") else {
        return false;
    };
    let rest = &tag[pos + "viewbox=".len()..];
    let q = rest.chars().next().unwrap_or('"');
    let rest = if q == '"' || q == '\'' { &rest[1..] } else { rest };
    let end = rest.find(q).unwrap_or(rest.len());
    let nums: Vec<f64> = rest[..end]
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|x| x.parse::<f64>().ok())
        .collect();
    nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0
}

fn svg_viewbox_tuple(svg: &str) -> Option<(f64, f64, f64, f64)> {
    let a = find_ci(svg, "<svg", 0)?;
    let gt = svg[a..].find('>')?;
    let tag = &svg[a..a + gt + 1];
    let low = tag.to_ascii_lowercase();
    let pos = low.find("viewbox=")?;
    let rest = &tag[pos + "viewbox=".len()..];
    let q = rest.chars().next().unwrap_or('"');
    let rest = if q == '"' || q == '\'' { &rest[1..] } else { rest };
    let end = rest.find(q).unwrap_or(rest.len());
    let nums: Vec<f64> = rest[..end]
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|x| x.parse::<f64>().ok())
        .collect();
    if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

fn tag_attr_f64(tag: &str, name: &str) -> Option<f64> {
    let low = tag.to_ascii_lowercase();
    let key = format!("{}=", name.to_ascii_lowercase());
    let pos = low.find(&key)?;
    let rest = &tag[pos + key.len()..];
    let rest = rest.trim_start_matches(['"', '\'']);
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    num.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn svg_tag_name(tag: &str) -> String {
    let inner = tag.trim_start_matches('<').trim_start_matches('/');
    inner
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn svg_geom_issues(svg: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let Some((vx, vy, vw, vh)) = svg_viewbox_tuple(svg) else {
        return issues;
    };
    let low = svg.to_ascii_lowercase();
    let mut i = 0usize;
    let mut shape_count = 0usize;
    let mut non_bg_shapes = 0usize;
    while let Some(rel) = low[i..].find('<') {
        let a = i + rel;
        let Some(relgt) = svg[a..].find('>') else { break };
        let gt = a + relgt;
        let tag = &svg[a..=gt];
        let trimmed_tag = tag.trim_start_matches('<').trim_start();
        if trimmed_tag.starts_with('/') || trimmed_tag.starts_with('!') || trimmed_tag.starts_with('?') {
            i = gt + 1;
            continue;
        }
        let name = svg_tag_name(tag);
        if tag.to_ascii_lowercase().contains("nan") || tag.to_ascii_lowercase().contains("infinity") {
            issues.push(format!("svg 含 NaN/Infinity 数值（<{}>）", name));
            break;
        }
        match name.as_str() {
            "text" | "tspan" => {
                let xtol = (vw * 0.15).max(20.0);
                let ytol = (vh * 0.15).max(20.0);
                if let Some(x) = tag_attr_f64(tag, "x") {
                    if x < vx - xtol || x > vx + vw + xtol {
                        issues.push(format!("svg <text> x={} 超出 viewBox 宽度 {}（文字可能被裁切）", x, vw));
                    }
                }
                if let Some(y) = tag_attr_f64(tag, "y") {
                    if y < vy - ytol || y > vy + vh + ytol {
                        issues.push(format!("svg <text> y={} 超出 viewBox 高度 {}（文字可能被裁切）", y, vh));
                    }
                }
            }
            "rect" | "circle" | "ellipse" | "line" | "polygon" | "polyline" | "path" => {
                shape_count += 1;
                let mut is_bg = false;
                if name == "rect" {
                    let x = tag_attr_f64(tag, "x").unwrap_or(0.0);
                    let y = tag_attr_f64(tag, "y").unwrap_or(0.0);
                    let w = tag_attr_f64(tag, "width").unwrap_or(0.0);
                    let h = tag_attr_f64(tag, "height").unwrap_or(0.0);
                    if w <= 0.0 || h <= 0.0 {
                        issues.push("svg <rect> 宽高必须为正数".into());
                    }
                    if w >= vw * 0.95 && h >= vh * 0.95 && x <= vx + 1.0 && y <= vy + 1.0 {
                        is_bg = true;
                    }
                    let tol = (vw.max(vh) * 0.35).max(80.0);
                    if x + w > vx + vw + tol || y + h > vy + vh + tol || x < vx - tol || y < vy - tol {
                        issues.push("svg <rect> 明显超出 viewBox".into());
                    }
                } else if name == "circle" {
                    let cx = tag_attr_f64(tag, "cx").unwrap_or(vx + vw / 2.0);
                    let cy = tag_attr_f64(tag, "cy").unwrap_or(vy + vh / 2.0);
                    let r = tag_attr_f64(tag, "r").unwrap_or(0.0);
                    if r <= 0.0 {
                        issues.push("svg <circle> 半径必须为正数".into());
                    }
                    let tol = (vw.max(vh) * 0.35).max(80.0);
                    if cx + r < vx - tol || cx - r > vx + vw + tol || cy + r < vy - tol || cy - r > vy + vh + tol {
                        issues.push("svg <circle> 明显超出 viewBox".into());
                    }
                } else if name == "line" {
                    for (ax, ay) in [("x1", "y1"), ("x2", "y2")] {
                        if let (Some(x), Some(y)) = (tag_attr_f64(tag, ax), tag_attr_f64(tag, ay)) {
                            let tol = (vw.max(vh) * 0.35).max(80.0);
                            if x < vx - tol || x > vx + vw + tol || y < vy - tol || y > vy + vh + tol {
                                issues.push("svg <line> 端点明显超出 viewBox".into());
                                break;
                            }
                        }
                    }
                }
                if !is_bg {
                    non_bg_shapes += 1;
                }
            }
            _ => {}
        }
        i = gt + 1;
    }
    let _ = shape_count;
    // store non-bg shapes count via a sentinel string parsed by caller (not exposed)
    issues.push(format!("__shapes={}", non_bg_shapes));
    issues
}

fn svg_has_script_or_external(svg: &str) -> bool {
    let low = svg.to_ascii_lowercase();
    low.contains("<script")
        || low.contains("<foreignobject")
        || low.contains("javascript:")
        || low.contains(" onload=")
        || low.contains(" onerror=")
        || low.contains(" href=\"http")
        || low.contains(" src=\"http")
        || low.contains(" href='http")
        || low.contains(" src='http")
}

// ---------------------------------------------------------------- board / regions / canvas normalization

fn normalize_piece_type(v: &Value, idx: usize) -> Option<Value> {
    if let Some(s) = v.as_str() {
        let id = s.trim().to_string();
        if id.is_empty() {
            return None;
        }
        return Some(json!({
            "id": id,
            "label": id,
            "side": id,
            "shape": "circle",
            "color": normalize_color(&id),
            "stroke": contrast_ink(&normalize_color(&id)),
            "glyph": ""
        }));
    }
    let _o = as_obj(v)?;
    let id = get_str(v, &["id", "type", "name"]);
    let id = if id.is_empty() {
        format!("type{}", idx + 1)
    } else {
        id
    };
    let side = {
        let s = get_str(v, &["side", "color", "owner"]);
        if s.is_empty() {
            id.clone()
        } else {
            s
        }
    };
    let color_raw = get_str(v, &["color", "fill", "tone"]);
    let color = if color_raw.is_empty() {
        normalize_color(&side)
    } else {
        normalize_color(&color_raw)
    };
    let stroke_raw = get_str(v, &["stroke", "border", "outline"]);
    let stroke = if stroke_raw.is_empty() {
        if color_luminance(&color) > 0.58 { "#B7C1CA".into() } else { "#58616D".into() }
    } else {
        normalize_color(&stroke_raw)
    };
    let text_color_raw = get_str(v, &["textColor", "text_color", "ink"]);
    let glyph = {
        let g = get_str(v, &["glyph", "icon", "symbol", "char"]);
        if g.is_empty() {
            get_str(v, &["label"])
        } else {
            g
        }
    };
    let shape = {
        let s = get_str(v, &["shape"]).to_ascii_lowercase();
        if s.is_empty() { "circle".into() } else { s }
    };
    let label = {
        let l = get_str(v, &["label", "name"]);
        if l.is_empty() { id.clone() } else { l }
    };
    let mut out = json!({
        "id": id,
        "label": label,
        "side": side,
        "shape": shape,
        "color": color,
        "stroke": stroke,
        "glyph": glyph
    });
    if !text_color_raw.is_empty() {
        out["textColor"] = json!(normalize_color(&text_color_raw));
    }
    Some(out)
}

fn point_xy(v: &Value) -> Option<(u64, u64, String, String)> {
    match v {
        Value::Array(a) => {
            if a.len() < 2 {
                return None;
            }
            let x = a.first()?.as_u64()?;
            let y = a.get(1)?.as_u64()?;
            let third = a.get(2).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let (side, typ) = if third.is_empty() {
                (String::new(), String::new())
            } else if matches!(third.as_str(), "w" | "white" | "白" | "b" | "black" | "黑" | "r" | "red" | "红") {
                let s = match third.as_str() {
                    "w" => "white".to_string(),
                    "b" => "black".to_string(),
                    "r" => "red".to_string(),
                    other => other.to_string(),
                };
                (s.clone(), s)
            } else {
                (String::new(), third)
            };
            Some((x, y, side, typ))
        }
        Value::Object(_) => {
            let x = get_u64(v, &["x", "c", "col", "column", "r"])?;
            let y = get_u64(v, &["y", "r", "row"])?;
            // Common {r,c} form should be row-major: r=y, c=x.
            let (x, y) = if v.get("r").is_some() && v.get("c").is_some() {
                (get_u64(v, &["c"]).unwrap_or(x), get_u64(v, &["r"]).unwrap_or(y))
            } else {
                (x, y)
            };
            let side = get_str(v, &["side", "color", "owner"]);
            let typ = get_str(v, &["type", "piece", "kind"]);
            Some((x, y, side, typ))
        }
        _ => None,
    }
}

fn normalize_points(v: Option<&Value>) -> Vec<Value> {
    let Some(v) = v else { return Vec::new() };
    let arr = if let Some(a) = v.as_array() {
        a.clone()
    } else if v.is_object() {
        vec![v.clone()]
    } else {
        return Vec::new();
    };
    let nested = arr.first().map(|x| x.is_array()).unwrap_or(false)
        || arr.first().map(|x| x.is_object()).unwrap_or(false);
    let items: Vec<&Value> = if nested && !(arr.len() == 2 && arr.iter().all(|x| x.is_u64())) {
        arr.iter().collect()
    } else {
        vec![v]
    };
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<(u64, u64)> = Vec::new();
    for it in items {
        if let Some((x, y, side, typ)) = point_xy(it) {
            if seen.contains(&(x, y)) {
                continue;
            }
            seen.push((x, y));
            let mut o = json!({"x": x, "y": y});
            if !side.is_empty() {
                o["side"] = json!(side);
            }
            if !typ.is_empty() {
                o["type"] = json!(typ);
            }
            out.push(o);
        }
    }
    out
}

pub fn normalize_board_scene(v: &Value) -> Value {
    let o = v.as_object();
    let base = json!({});
    let _ = (o, base);
    let size = get_u64(v, &["size", "n"]).unwrap_or(0);
    let w = get_u64(v, &["w", "width", "cols", "columns"]).unwrap_or(size);
    let h = get_u64(v, &["h", "height", "rows"]).unwrap_or(size);
    let w = if w == 0 { 9 } else { w.min(40) };
    let h = if h == 0 { 9 } else { h.min(40) };

    let theme_raw = get_str(v, &["theme", "style", "background"]).to_ascii_lowercase();
    let theme = match theme_raw.as_str() {
        "checker" | "checkerboard" | "chess" => "checker",
        "plain" | "slate" | "dark" => "plain",
        "paper" | "light" => "paper",
        _ => "wood",
    };
    let placement_raw = get_str(v, &["placement", "cells"]).to_ascii_lowercase();
    let placement = if placement_raw.contains("cell") {
        "cell"
    } else if placement_raw.contains("inter") {
        "intersection"
    } else if theme == "checker" {
        "cell"
    } else {
        "intersection"
    };
    let shape = {
        let s = get_str(v, &["shape", "kind"]).to_ascii_lowercase();
        match s.as_str() {
            "hex" | "hexagon" => "hex".to_string(),
            "free" | "freeform" => "free".to_string(),
            _ => "grid".to_string(),
        }
    };

    let mut piece_types: Vec<Value> = Vec::new();
    if let Some(a) = v.get("pieceTypes").or_else(|| v.get("piece_types")).or_else(|| v.get("types")).and_then(|x| x.as_array()) {
        for (i, pt) in a.iter().enumerate() {
            if let Some(n) = normalize_piece_type(pt, i) {
                piece_types.push(n);
            }
        }
    }

    let pieces_src = v.get("pieces").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut pieces: Vec<Value> = Vec::new();
    let mut seen_piece_xy: Vec<(u64, u64)> = Vec::new();
    for p in pieces_src {
        let parsed = if let Some((x, y, side, typ)) = point_xy(&p) {
            Some((x, y, side, typ))
        } else {
            None
        };
        let Some((x, y, mut side, mut typ)) = parsed else { continue };
        if seen_piece_xy.contains(&(x, y)) {
            continue;
        }
        seen_piece_xy.push((x, y));
        if typ.is_empty() {
            typ = if side.is_empty() { "piece".into() } else { side.clone() };
        }
        if side.is_empty() {
            side = typ.clone();
        }
        // Ensure a declared pieceType exists for every piece type.
        if !piece_types.iter().any(|pt| pt["id"].as_str() == Some(typ.as_str())) {
            let color = normalize_color(if side.is_empty() { &typ } else { &side });
            piece_types.push(json!({
                "id": typ,
                "label": typ,
                "side": side,
                "shape": "circle",
                "color": color,
                "stroke": contrast_ink(&color),
                "glyph": ""
            }));
        }
        pieces.push(json!({
            "x": x,
            "y": y,
            "type": typ,
            "side": side
        }));
    }
    // Normalize side on each pieceType to match piece type id if missing.
    for pt in piece_types.iter_mut() {
        let side = pt.get("side").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if side.is_empty() {
            if let Some(id) = pt.get("id").and_then(|x| x.as_str()) {
                pt["side"] = json!(id);
            }
        }
        let color = pt.get("color").and_then(|x| x.as_str()).unwrap_or("#8A94A0").to_string();
        if !is_valid_color(&color) {
            pt["color"] = json!(normalize_color(&color));
        }
    }

    let stars = normalize_points(v.get("stars").or_else(|| v.get("starPoints")))
        .into_iter()
        .filter_map(|p| {
            let x = p.get("x")?.as_u64()?;
            let y = p.get("y")?.as_u64()?;
            Some(json!([x, y]))
        })
        .collect::<Vec<_>>();

    let sides: Vec<String> = {
        let mut out: Vec<String> = Vec::new();
        for s in string_list(v, &["sides", "sideList"]) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        for pt in &piece_types {
            if let Some(s) = pt.get("side").and_then(|x| x.as_str()) {
                let s = s.trim().to_string();
                if !s.is_empty() && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    };

    let show_coords = get_bool(v, &["showCoords", "show_coords", "coords"]).unwrap_or(false);
    let marks: Vec<Value> = v
        .get("marks")
        .or_else(|| v.get("annotations"))
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let mo = m.as_object()?;
                    let kind_raw = get_str(m, &["kind", "type", "shape"]).to_ascii_lowercase();
                    let kind = match kind_raw.as_str() {
                        "dot" => "dot",
                        "arrow" | "line" => "arrow",
                        "label" | "text" => "label",
                        "highlight" | "cell" | "zone" => "highlight",
                        _ => "ring",
                    };
                    let x = get_u64(m, &["x", "c", "col"]).unwrap_or(0);
                    let y = get_u64(m, &["y", "r", "row"]).unwrap_or(0);
                    let mut out = json!({
                        "kind": kind,
                        "x": x,
                        "y": y,
                        "color": normalize_color(&get_str(m, &["color", "tone"])),
                        "label": get_str(m, &["label", "text", "title"])
                    });
                    if let Some(x2) = get_u64(m, &["x2", "toX", "to_x"]) {
                        out["x2"] = json!(x2);
                    }
                    if let Some(y2) = get_u64(m, &["y2", "toY", "to_y"]) {
                        out["y2"] = json!(y2);
                    }
                    if let Some(r) = mo.get("r").and_then(|z| z.as_f64()) {
                        out["r"] = json!(r);
                    }
                    let _ = i;
                    Some(out)
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "kind": "board",
        "w": w,
        "h": h,
        "shape": shape,
        "theme": theme,
        "placement": placement,
        "pieceTypes": piece_types,
        "pieces": pieces,
        "stars": stars,
        "marks": marks,
        "sides": sides,
        "showCoords": show_coords,
        "caption": get_str(v, &["caption", "title"])
    })
}

fn normalize_region(v: &Value, idx: usize) -> Option<Value> {
    let _o = as_obj(v)?;
    let id = {
        let s = get_str(v, &["id", "key", "name"]);
        if s.is_empty() { format!("r{}", idx + 1) } else { s }
    };
    let label = {
        let s = get_str(v, &["label", "text", "title"]);
        if s.is_empty() { id.clone() } else { s }
    };
    let shape = {
        let s = get_str(v, &["shape"]).to_ascii_lowercase();
        match s.as_str() {
            "circle" | "ellipse" | "poly" | "polygon" | "rect" | "rectangle" => {
                if s == "rectangle" { "rect".into() } else if s == "polygon" { "poly".into() } else { s }
            }
            _ => "rect".to_string(),
        }
    };
    let x = get_u64(v, &["x", "left"]).unwrap_or(0) as f64;
    let y = get_u64(v, &["y", "top"]).unwrap_or(0) as f64;
    let mut w = get_u64(v, &["w", "width"]).unwrap_or(0) as f64;
    let mut h = get_u64(v, &["h", "height"]).unwrap_or(0) as f64;
    if w <= 0.0 || h <= 0.0 {
        if let Some(a) = v.get("bbox").and_then(|b| b.as_array()) {
            if a.len() >= 4 {
                let bx = a[0].as_f64().unwrap_or(x);
                let by = a[1].as_f64().unwrap_or(y);
                let bw = a[2].as_f64().unwrap_or(0.0);
                let bh = a[3].as_f64().unwrap_or(0.0);
                return Some(json!({"id": id, "label": label, "shape": shape, "x": bx, "y": by, "w": bw, "h": bh}));
            }
        }
    }
    if w <= 0.0 {
        w = 24.0;
    }
    if h <= 0.0 {
        h = 24.0;
    }
    let mut out = json!({
        "id": id,
        "label": label,
        "shape": shape,
        "x": x,
        "y": y,
        "w": w,
        "h": h
    });
    if let Some(pts) = v.get("points").and_then(|p| p.as_array()) {
        out["points"] = json!(pts);
    }
    let _ = &mut out;
    Some(out)
}

pub fn normalize_regions_scene(v: &Value) -> Value {
    let width = get_u64(v, &["width", "w"]).unwrap_or(360).clamp(80, 1400);
    let height = get_u64(v, &["height", "h"]).unwrap_or(240).clamp(60, 1000);
    let bg_raw = get_str(v, &["backgroundSvg", "background_svg", "svg", "background"]);
    let background_svg = if bg_raw.trim().starts_with('<') {
        normalize_svg(&bg_raw)
    } else {
        String::new()
    };
    let mut regions: Vec<Value> = v
        .get("regions")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().enumerate().filter_map(|(i, r)| normalize_region(r, i)).collect())
        .unwrap_or_default();
    for r in regions.iter_mut() {
        let mut x = r.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let mut y = r.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let mut w = r.get("w").and_then(|v| v.as_f64()).unwrap_or(16.0);
        let mut h = r.get("h").and_then(|v| v.as_f64()).unwrap_or(16.0);
        let max_w = width as f64;
        let max_h = height as f64;
        if w > max_w - 4.0 { w = (max_w - 4.0).max(8.0); }
        if h > max_h - 4.0 { h = (max_h - 4.0).max(8.0); }
        if x < 0.0 { x = 0.0; }
        if y < 0.0 { y = 0.0; }
        if x + w > max_w { x = (max_w - w).max(0.0); }
        if y + h > max_h { y = (max_h - h).max(0.0); }
        r["x"] = json!(x);
        r["y"] = json!(y);
        r["w"] = json!(w);
        r["h"] = json!(h);
    }
    for (idx, r) in regions.iter_mut().enumerate() {
        let lab = r.get("label").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if ["干扰", "正确", "错误", "答案", "多余", "不对"].iter().any(|k| lab.contains(k)) {
            let neutral = if idx < 26 { ((b'A' + idx as u8) as char).to_string() } else { format!("R{}", idx + 1) };
            r["label"] = json!(neutral);
        }
    }
    json!({
        "kind": "regions",
        "width": width,
        "height": height,
        "backgroundSvg": background_svg,
        "regions": regions,
        "caption": get_str(v, &["caption", "title"])
    })
}

pub fn normalize_canvas_scene(v: &Value) -> Value {
    let width = get_u64(v, &["width", "w"]).unwrap_or(360).clamp(100, 1400);
    let height = get_u64(v, &["height", "h"]).unwrap_or(240).clamp(80, 1000);
    let bg_raw = get_str(v, &["backgroundSvg", "background_svg", "svg"]);
    let background_svg = if bg_raw.trim().starts_with('<') {
        normalize_svg(&bg_raw)
    } else {
        String::new()
    };
    let tools = {
        let t = string_list(v, &["tools"]);
        let filtered: Vec<String> = t
            .into_iter()
            .filter_map(|x| {
                let l = x.to_ascii_lowercase();
                if l.contains("pen") || l.contains("pencil") || l.contains("free") || l.contains("draw") || l.contains("brush") {
                    Some("pen".to_string())
                } else if l.contains("line") || l.contains("arrow") || l.contains("stroke") {
                    Some("line".to_string())
                } else if l.contains("rect") || l.contains("box") || l.contains("shape") || l.contains("square") {
                    Some("rect".to_string())
                } else if l.contains("eras") {
                    Some("eraser".to_string())
                } else if l.contains("text") || l.contains("label") {
                    Some("text".to_string())
                } else {
                    None
                }
            })
            .collect();
        if filtered.is_empty() {
            vec!["pen".to_string(), "line".to_string(), "rect".to_string(), "eraser".to_string()]
        } else {
            filtered
        }
    };
    json!({
        "kind": "canvas",
        "width": width,
        "height": height,
        "backgroundSvg": background_svg,
        "tools": tools,
        "prompt": get_str(v, &["prompt", "hint", "caption"])
    })
}

// ---------------------------------------------------------------- doc normalization

fn xml_attr_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Convert an object-form SVG description (viewBox + shapes/elements array) to SVG markup.
fn structured_svg_to_string(v: &Value) -> String {
    let vb = get_str(v, &["viewBox", "viewbox"]);
    let w = get_u64(v, &["width", "w"]).unwrap_or(0);
    let h = get_u64(v, &["height", "h"]).unwrap_or(0);
    let vbox = if !vb.is_empty() {
        vb
    } else if w > 0 && h > 0 {
        format!("0 0 {} {}", w, h)
    } else {
        String::new()
    };
    let arr = v
        .get("shapes")
        .or_else(|| v.get("elements"))
        .or_else(|| v.get("children"))
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    if arr.is_empty() && vbox.is_empty() {
        return String::new();
    }
    let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\"");
    if !vbox.is_empty() {
        out.push_str(&format!(" viewBox=\"{}\"", xml_attr_escape(&vbox)));
    } else {
        out.push_str(&format!(" viewBox=\"0 0 {} {}\"", w.max(300), h.max(200)));
    }
    out.push('>');
    for sh in arr {
        let typ = get_str(&sh, &["type", "tag", "kind", "shape"]).to_ascii_lowercase();
        let tag = match typ.as_str() {
            "rect" | "circle" | "ellipse" | "line" | "polygon" | "polyline" | "path" | "text" | "tspan" | "g" => typ.clone(),
            "square" => "rect".into(),
            "label" => "text".into(),
            _ => continue,
        };
        if tag == "rect" {
            let w0 = sh.get("width").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let h0 = sh.get("height").and_then(|x| x.as_f64()).unwrap_or(0.0);
            if w0 <= 0.0 || h0 <= 0.0 {
                continue;
            }
        }
        out.push('<');
        out.push_str(&tag);
        let mut attrs: Vec<(String, String)> = Vec::new();
        for (k, key) in [
            ("x", "x"), ("y", "y"), ("width", "width"), ("height", "height"),
            ("rx", "rx"), ("ry", "ry"), ("cx", "cx"), ("cy", "cy"), ("r", "r"),
            ("x1", "x1"), ("y1", "y1"), ("x2", "x2"), ("y2", "y2"),
            ("points", "points"), ("d", "d"), ("fill", "fill"), ("stroke", "stroke"),
            ("opacity", "opacity"), ("transform", "transform"),
        ] {
            if let Some(x) = sh.get(key).or_else(|| sh.get(k)) {
                if let Some(sv) = x.as_str() {
                    attrs.push((k.to_string(), sv.to_string()));
                } else if x.is_number() {
                    attrs.push((k.to_string(), x.to_string()));
                }
            }
        }
        for (from, to) in [
            ("strokeWidth", "stroke-width"), ("stroke-width", "stroke-width"),
            ("fontSize", "font-size"), ("font-size", "font-size"),
            ("textAnchor", "text-anchor"), ("text-anchor", "text-anchor"),
            ("fontFamily", "font-family"), ("font-family", "font-family"),
            ("fontWeight", "font-weight"), ("font-weight", "font-weight"),
            ("fillOpacity", "fill-opacity"), ("fill-opacity", "fill-opacity"),
            ("strokeOpacity", "stroke-opacity"), ("stroke-opacity", "stroke-opacity"),
            ("stroke_width", "stroke-width"), ("font_size", "font-size"),
            ("text_anchor", "text-anchor"), ("font_family", "font-family"),
            ("font_weight", "font-weight"), ("fill_opacity", "fill-opacity"),
        ] {
            if let Some(x) = sh.get(from) {
                if let Some(sv) = x.as_str() {
                    attrs.push((to.to_string(), sv.to_string()));
                } else if x.is_number() {
                    attrs.push((to.to_string(), x.to_string()));
                }
            }
        }
        if tag == "circle" && !attrs.iter().any(|(k, _)| k == "r") {
            if let Some(rad) = sh.get("radius").and_then(|x| x.as_f64()).filter(|x| *x > 0.0) {
                attrs.push(("r".to_string(), rad.to_string()));
            } else {
                continue;
            }
        }
        if tag == "ellipse" {
            if !attrs.iter().any(|(k, _)| k == "rx") || !attrs.iter().any(|(k, _)| k == "ry") {
                continue;
            }
        }
        for (k, val) in attrs {
            out.push_str(&format!(" {}=\"{}\"", k, xml_attr_escape(&val)));
        }
        out.push('>');
        if tag == "text" || tag == "tspan" {
            let txt = get_str(&sh, &["text", "content", "value", "label"]);
            out.push_str(&xml_attr_escape(&txt));
        }
        out.push_str(&format!("</{}>", tag));
    }
    out.push_str("</svg>");
    out
}

fn regions_scene_to_svg(scene: &Value) -> String {
    let width = get_u64(scene, &["width"]).unwrap_or(360);
    let height = get_u64(scene, &["height"]).unwrap_or(240);
    let bg = scene.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
    let clean_bg = normalize_svg(bg);
    let inner = if let (Some(a), Some(b)) = (clean_bg.find('>'), clean_bg.rfind("</svg>")) {
        if b > a { clean_bg[a + 1..b].to_string() } else { String::new() }
    } else {
        String::new()
    };
    let mut out = format!("<svg viewBox=\"0 0 {} {}\" xmlns=\"http://www.w3.org/2000/svg\">", width, height);
    out.push_str(&inner);
    if let Some(regs) = scene.get("regions").and_then(|x| x.as_array()) {
        for r in regs {
            let x = r.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let y = r.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let w = r.get("w").and_then(|v| v.as_f64()).unwrap_or(20.0);
            let h = r.get("h").and_then(|v| v.as_f64()).unwrap_or(20.0);
            let shape = r.get("shape").and_then(|v| v.as_str()).unwrap_or("rect");
            let lab = r.get("label").and_then(|v| v.as_str()).unwrap_or("");
            let mut shape_svg = String::new();
            if shape == "circle" || shape == "ellipse" {
                shape_svg.push_str(&format!("<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"rgba(156,198,210,.10)\" stroke=\"#9CC6D2\" stroke-width=\"1.2\"/>", x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0));
            } else {
                shape_svg.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"5\" fill=\"rgba(156,198,210,.10)\" stroke=\"#9CC6D2\" stroke-width=\"1.2\"/>", x, y, w, h));
            }
            if !lab.trim().is_empty() {
                shape_svg.push_str(&format!("<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" dominant-baseline=\"middle\" font-size=\"11\" fill=\"#E2E9EF\">{}</text>", x + w / 2.0, y + h / 2.0, xml_attr_escape(lab.trim())));
            }
            out.push_str(&shape_svg);
        }
    }
    out.push_str("</svg>");
    out
}

fn normalize_component(v: &Value, scene: &Value, legacy: bool) -> Option<Value> {
    let _o = as_obj(v)?;
    let raw_type = get_str(v, &["type", "kind"]).to_ascii_lowercase();
    let typ = match raw_type.as_str() {
        "markdown" | "prose" | "paragraph" | "text" => "markdown",
        "callout" | "note" | "tip" | "warning" | "keypoint" => "callout",
        "table" => "table",
        "svg" | "diagram" | "figure" => "svg",
        "board" | "grid" => "board",
        "regions" | "region" | "hotspots" => "regions",
        "canvas" | "draw" | "drawing" => "canvas",
        "html" => "html",
        _ => {
            if v.get("svg").is_some() {
                "svg"
            } else if v.get("rows").is_some() {
                "table"
            } else if v.get("text").is_some() || v.get("content").is_some() {
                "markdown"
            } else {
                return None;
            }
        }
    };
    match typ {
        "markdown" => {
            let mut text = get_str(v, &["text", "content", "markdown", "body"]);
            if text.is_empty() {
                text = v.as_str().unwrap_or("").trim().to_string();
            }
            Some(json!({"type": "markdown", "text": text}))
        }
        "callout" => {
            let tone_raw = get_str(v, &["tone", "variant", "style"]).to_ascii_lowercase();
            let tone = match tone_raw.as_str() {
                "warn" | "warning" | "error" | "danger" => "warn",
                "tip" | "success" | "ok" => "tip",
                "key" | "keypoint" | "important" => "key",
                _ => "info",
            };
            Some(json!({
                "type": "callout",
                "tone": tone,
                "title": get_str(v, &["title", "heading"]),
                "text": get_str(v, &["text", "content", "markdown", "body"])
            }))
        }
        "table" => {
            let headers = string_list(v, &["headers", "header", "cols"]);
            let rows = v
                .get("rows")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .map(|r| {
                            if let Some(arr) = r.as_array() {
                                arr.iter()
                                    .map(|c| c.as_str().map(|s| s.to_string()).unwrap_or_else(|| c.to_string()))
                                    .collect::<Vec<_>>()
                            } else {
                                vec![r.as_str().unwrap_or("").to_string()]
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            Some(json!({
                "type": "table",
                "headers": headers,
                "rows": rows,
                "caption": get_str(v, &["caption", "title"])
            }))
        }
        "svg" => {
            let mut raw = get_str(v, &["svg", "content", "html", "markup"]);
            if raw.trim().is_empty() {
                raw = structured_svg_to_string(v);
            }
            if raw.trim().is_empty() {
                return None;
            }
            Some(json!({
                "type": "svg",
                "svg": normalize_svg(&raw),
                "caption": get_str(v, &["caption", "title", "alt"])
            }))
        }
        "board" => {
            let mut comp_scene = if scene.get("kind").and_then(|x| x.as_str()) == Some("board")
                && (v.get("ref").is_some()
                    || (v.get("pieces").is_none()
                        && v.get("pieceTypes").is_none()
                        && v.get("w").is_none()
                        && v.get("size").is_none()))
            {
                scene.clone()
            } else if v.get("scene").is_some() {
                normalize_board_scene(&v["scene"])
            } else if v.get("pieces").is_some() || v.get("pieceTypes").is_some() || v.get("size").is_some() {
                normalize_board_scene(v)
            } else {
                scene.clone()
            };
            if comp_scene.get("kind").and_then(|x| x.as_str()) != Some("board") {
                return None;
            }
            if let Some(c) = v.get("caption").and_then(|x| x.as_str()) {
                comp_scene["caption"] = json!(c);
            }
            Some(json!({"type": "board", "scene": comp_scene, "caption": get_str(v, &["caption", "title"])}))
        }
        "regions" => {
            let sc = if scene.get("kind").and_then(|x| x.as_str()) == Some("regions") {
                scene.clone()
            } else if v.get("scene").is_some() {
                normalize_regions_scene(&v["scene"])
            } else {
                normalize_regions_scene(v)
            };
            Some(json!({"type": "regions", "scene": sc, "caption": get_str(v, &["caption", "title"])}))
        }
        "canvas" => {
            let sc = if scene.get("kind").and_then(|x| x.as_str()) == Some("canvas") {
                scene.clone()
            } else if v.get("scene").is_some() {
                normalize_canvas_scene(&v["scene"])
            } else {
                normalize_canvas_scene(v)
            };
            Some(json!({"type": "canvas", "scene": sc, "caption": get_str(v, &["caption", "title"])}))
        }
        "html" => {
            let raw = get_str(v, &["html", "content", "raw"]);
            if raw.trim().is_empty() {
                return None;
            }
            Some(json!({
                "type": "html",
                "html": raw,
                "legacy": legacy
            }))
        }
        _ => None,
    }
}

fn normalize_interaction(v: &Value, scene: &Value) -> Value {
    let raw_type = get_str(v, &["type", "kind"]).to_ascii_lowercase();
    match raw_type.as_str() {
        "board" => {
            let scenes = scene.get("sides").and_then(|x| x.as_array());
            let mut sides = string_list(v, &["sides", "allowedSides", "allowed_sides"]);
            if sides.is_empty() {
                if let Some(a) = scenes {
                    sides = a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
                }
            }
            let mode_raw = get_str(v, &["mode", "action", "interaction"]).to_ascii_lowercase();
            let mode = match mode_raw.as_str() {
                "place" | "put" | "drop" => "place",
                "move" | "moves" => "move",
                "select" | "pick" => "select",
                _ => "mark",
            };
            let can_pick = get_bool(v, &["canPickSides", "can_pick_sides"])
                .unwrap_or_else(|| sides.len() > 1 && mode == "place");
            let default_side = {
                let s = get_str(v, &["defaultSide", "default_side"]);
                if s.is_empty() {
                    sides.first().cloned().unwrap_or_default()
                } else {
                    s
                }
            };
            let occ_policy = {
                let p = get_str(v, &["occupiedPolicy", "occupied_policy"]).to_ascii_lowercase();
                match p.as_str() {
                    "replace" | "overwrite" => "replace",
                    "allow" | "any" => "allow",
                    _ => "block",
                }
            };
            let mut out = json!({
                "type": "board",
                "mode": mode,
                "sides": sides,
                "canPickSides": can_pick,
                "defaultSide": default_side,
                "occupiedPolicy": occ_policy,
                "multi": get_bool(v, &["multi", "multiple"]).unwrap_or(false),
                "requiredCount": get_u64(v, &["requiredCount", "required_count", "count"]).unwrap_or(0)
            });
            if let Some(p) = v.get("placeholder").and_then(|x| x.as_str()) {
                out["placeholder"] = json!(p);
            }
            out
        }
        "regions" => {
            let mode_raw = get_str(v, &["mode"]).to_ascii_lowercase();
            json!({
                "type": "regions",
                "mode": if mode_raw == "mark" { "mark" } else { "select" },
                "multi": get_bool(v, &["multi", "multiple"]).unwrap_or(false),
                "requiredCount": get_u64(v, &["requiredCount", "required_count", "count"]).unwrap_or(0)
            })
        }
        "canvas" => {
            let tools = {
                let t = string_list(v, &["tools"]);
                if t.is_empty() {
                    scene.get("tools").cloned().unwrap_or_else(|| json!(["pen", "line", "rect", "eraser"]))
                } else {
                    json!(t)
                }
            };
            json!({
                "type": "canvas",
                "tools": tools,
                "requireStrokes": get_bool(v, &["requireStrokes", "require_strokes"]).unwrap_or(true)
            })
        }
        "choice" => {
            let options = {
                let o = string_list(v, &["options", "choices"]);
                if o.is_empty() {
                    string_list(v, &["items"])
                } else {
                    o
                }
            };
            json!({
                "type": "choice",
                "options": options,
                "multi": get_bool(v, &["multi", "multiple"]).unwrap_or(false)
            })
        }
        "code" => {
            let language = {
                let l = get_str(v, &["language", "lang"]);
                if l.is_empty() { "text".to_string() } else { l }
            };
            json!({
                "type": "code",
                "language": language,
                "starter": get_str(v, &["starter", "template", "placeholder"]),
                "placeholder": get_str(v, &["placeholder"])
            })
        }
        "match" | "matching" | "pair" | "pairing" | "connect" | "connect_lines" | "label_match" => {
            let left = text_items(v, &["left", "items", "prompts", "questions", "rows", "from"]);
            let right = text_items(v, &["right", "options", "labels", "choices", "targets", "to"]);
            json!({
                "type": "match",
                "left": left,
                "right": right,
                "prompt": get_str(v, &["prompt", "instruction", "placeholder"]),
                "allowReuse": get_bool(v, &["allowReuse", "allow_reuse"]).unwrap_or(true)
            })
        }
        "order" | "sequence" | "sort" => {
            let items = string_list(v, &["items", "options", "steps", "choices", "sequence"]);
            json!({
                "type": "order",
                "items": items,
                "prompt": get_str(v, &["prompt", "instruction", "placeholder"]),
                "requiredCount": get_u64(v, &["requiredCount", "required_count", "pickCount", "pick_count"]).unwrap_or(0)
            })
        }
        "speak" | "speech" | "recite" | "read_aloud" | "oral" => {
            let mut material = string_list(v, &["material", "script", "lines", "lines_to_read", "text"]);
            if material.is_empty() {
                if let Some(one) = v.get("material").and_then(|x| x.as_str()) {
                    if !one.trim().is_empty() {
                        material = vec![one.trim().to_string()];
                    }
                }
            }
            json!({
                "type": "speak",
                "material": material,
                "prompt": get_str(v, &["prompt", "instruction", "title"]),
                "checklist": string_list(v, &["checklist", "criteria", "tips"])
            })
        }
        "table" | "spreadsheet" | "grid_input" | "fill_table" => {
            let mut headers = string_list(v, &["headers", "columns", "cols"]);
            let mut rows: Vec<Vec<String>> = v
                .get("rows")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .map(|r| {
                            if let Some(arr) = r.as_array() {
                                arr.iter().map(|c| c.as_str().map(|s| s.to_string()).unwrap_or_else(|| c.to_string())).collect()
                            } else if let Some(s) = r.as_str() {
                                vec![s.to_string()]
                            } else {
                                vec![String::new()]
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            if rows.is_empty() {
                let rc = get_u64(v, &["rowCount", "row_count", "rowsCount"]).unwrap_or(2).clamp(1, 30) as usize;
                let cols = get_u64(v, &["colCount", "col_count"]).unwrap_or(headers.len().max(1) as u64).clamp(1, 12) as usize;
                for _ in 0..rc {
                    rows.push(vec![String::new(); cols]);
                }
            }
            if headers.is_empty() {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).clamp(1, 12);
                headers = (0..cols).map(|i| format!("列{}", (b'A' + i as u8) as char)).collect();
            }
            json!({
                "type": "table",
                "headers": headers,
                "rows": rows,
                "prompt": get_str(v, &["prompt", "instruction", "placeholder"])
            })
        }
        "text" | "" => json!({
            "type": "text",
            "placeholder": get_str(v, &["placeholder", "hint"]),
            "multiline": get_bool(v, &["multiline"]).unwrap_or(true)
        }),
        other => {
            // Tolerate common model-invented aliases by matching a known primitive family.
            let low = other.to_ascii_lowercase();
            let aliased = if low.contains("region") || low.contains("hotspot") || low.contains("zone") {
                "regions"
            } else if low.contains("canvas") || low.contains("draw") || low.contains("sketch") {
                "canvas"
            } else if low.contains("code") || low.contains("program") {
                "code"
            } else if low.contains("choice") || low.contains("option") || low.contains("select") {
                "choice"
            } else if low.contains("board") || low.contains("grid") || low.contains("cell") {
                "board"
            } else if low.contains("text") || low.contains("input") || low.contains("write") || low.contains("answer") {
                "text"
            } else {
                ""
            };
            if !aliased.is_empty() {
                let mut v = v.clone();
                v["type"] = json!(aliased);
                normalize_interaction(&v, scene)
            } else {
                json!({"type": other})
            }
        }
    }
}

fn resolve_choice_token(options: &[String], token: &str) -> Option<String> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(exact) = options.iter().find(|o| o.trim() == t) {
        return Some(exact.clone());
    }
    if t.chars().count() == 1 {
        let ch = t.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphabetic() {
            let idx = (ch as u8 - b'A') as usize;
            if let Some(o) = options.get(idx) {
                return Some(o.clone());
            }
        }
    }
    if let Ok(n) = t.parse::<usize>() {
        if let Some(o) = options.get(n) {
            return Some(o.clone());
        }
        if n >= 1 {
            if let Some(o) = options.get(n - 1) {
                return Some(o.clone());
            }
        }
    }
    None
}

fn normalize_answer_key(interaction: &Value, scene: &Value, raw: Option<&Value>) -> Value {
    let itype = interaction.get("type").and_then(|x| x.as_str()).unwrap_or("text");
    let mut src = raw.cloned().unwrap_or_else(|| json!({}));
    if !src.is_object() {
        src = json!({"answer": src});
    }
    let opts: Vec<String> = interaction
        .get("options")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    match itype {
        "board" => {
            let points_val = src
                .get("points")
                .or_else(|| src.get("answer"))
                .or_else(|| src.get("coordinates"))
                .or_else(|| src.get("cells"))
                .cloned();
            let points = normalize_points(points_val.as_ref());
            let mut out = json!({"points": points});
            if let Some(moves) = src.get("moves").and_then(|x| x.as_array()) {
                let mut ms = Vec::new();
                for m in moves {
                    let from = m.get("from").and_then(|x| point_xy(x)).map(|(x, y, _, _)| json!({"x": x, "y": y}));
                    let to = m.get("to").and_then(|x| point_xy(x)).map(|(x, y, _, _)| json!({"x": x, "y": y}));
                    if let (Some(f), Some(t)) = (from, to) {
                        ms.push(json!({"from": f, "to": t}));
                    }
                }
                out["moves"] = json!(ms);
            }
            if let Some(s) = src.get("side").and_then(|x| x.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    out["side"] = json!(s);
                }
            }
            out
        }
        "choice" => {
            let multi = interaction.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            let raw_ans = src
                .get("choices")
                .or_else(|| src.get("choice"))
                .or_else(|| src.get("answer"))
                .or_else(|| src.get("correct"))
                .cloned()
                .unwrap_or(Value::Null);
            let tokens: Vec<String> = match &raw_ans {
                Value::Array(a) => a
                    .iter()
                    .map(|x| {
                        if let Some(s) = x.as_str() {
                            s.to_string()
                        } else if let Some(n) = x.as_u64() {
                            n.to_string()
                        } else {
                            String::new()
                        }
                    })
                    .filter(|s| !s.trim().is_empty())
                    .collect(),
                Value::String(s) => {
                    if multi && (s.contains('、') || s.contains(',') || s.contains('，')) {
                        s.split(['、', ',', '，'])
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect()
                    } else {
                        vec![s.clone()]
                    }
                }
                Value::Number(n) => vec![n.to_string()],
                _ => Vec::new(),
            };
            let resolved: Vec<String> = tokens
                .iter()
                .filter_map(|t| resolve_choice_token(&opts, t).or_else(|| Some(t.trim().to_string()).filter(|s| !s.is_empty())))
                .collect();
            if multi {
                json!({"choices": resolved})
            } else {
                json!({"choice": resolved.first().cloned().unwrap_or_default()})
            }
        }
        "regions" => {
            let raw_ans = src
                .get("regions")
                .or_else(|| src.get("answer"))
                .or_else(|| src.get("ids"))
                .or_else(|| src.get("labels"))
                .cloned()
                .unwrap_or(Value::Null);
            let tokens: Vec<String> = match raw_ans {
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect(),
                Value::String(s) => s
                    .split([' ', ',', '，', '、', ';', '；'])
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect(),
                _ => Vec::new(),
            };
            // map labels -> ids
            let mut ids = Vec::new();
            let regions = scene.get("regions").and_then(|x| x.as_array());
            for t in tokens {
                let mut found = None;
                if let Some(rs) = regions {
                    for r in rs {
                        let id = r.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        let lab = r.get("label").and_then(|x| x.as_str()).unwrap_or("");
                        if id == t || lab == t {
                            found = Some(id.to_string());
                            break;
                        }
                    }
                }
                ids.push(found.unwrap_or(t));
            }
            json!({"regions": ids})
        }
        "table" => {
            fn parse_a1_cell(key: &str) -> Option<(u64, u64)> {
                let chars: Vec<char> = key.trim().chars().collect();
                let mut i = 0usize;
                while i < chars.len() && chars[i].is_ascii_alphabetic() { i += 1; }
                if i == 0 || i >= chars.len() { return None; }
                let mut col = 0u64;
                for c in &chars[..i] { col = col * 26 + (c.to_ascii_uppercase() as u8 - b'A') as u64 + 1; }
                let row: u64 = chars[i..].iter().collect::<String>().parse().ok()?;
                if row == 0 { return None; }
                Some((row - 1, col - 1))
            }
            let mut cells: Vec<Value> = Vec::new();
            if let Some(a) = src.get("cells").and_then(|x| x.as_array()) {
                for c in a {
                    let r = get_u64(c, &["r", "row"]).unwrap_or(0);
                    let cc = get_u64(c, &["c", "col", "column"]).unwrap_or(0);
                    let val = get_str(c, &["value", "text", "answer"]);
                    cells.push(json!({"r": r, "c": cc, "value": val}));
                }
            } else if let Some(o) = src.get("cells").and_then(|x| x.as_object()) {
                for (k, v) in o {
                    if let Some((r, c)) = parse_a1_cell(k) {
                        let val = v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string());
                        cells.push(json!({"r": r, "c": c, "value": val}));
                    }
                }
            } else if let Some(rows) = src.get("table").or_else(|| src.get("rows")).and_then(|x| x.as_array()) {
                for (ri, row) in rows.iter().enumerate() {
                    if let Some(arr) = row.as_array() {
                        for (ci, v) in arr.iter().enumerate() {
                            let val = v.as_str().map(|s| s.to_string()).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
                            if !val.trim().is_empty() {
                                cells.push(json!({"r": ri, "c": ci, "value": val}));
                            }
                        }
                    }
                }
            }
            json!({"cells": cells})
        }
        "match" => {
            let lefts: Vec<String> = interaction.get("left").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let rights: Vec<String> = interaction.get("right").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let resolve_left = |tok: &str| -> String {
                resolve_choice_token(&lefts, tok).unwrap_or_else(|| tok.trim().to_string())
            };
            let resolve_right = |tok: &str| -> String {
                resolve_choice_token(&rights, tok).unwrap_or_else(|| tok.trim().to_string())
            };
            let mut pairs: Vec<Value> = Vec::new();
            let mut push_pair = |l: String, r: String| {
                if !l.trim().is_empty() {
                    pairs.push(json!({"left": resolve_left(&l), "right": resolve_right(&r)}));
                }
            };
            let raw_ans = src.get("pairs").or_else(|| src.get("matches")).or_else(|| src.get("answer")).or_else(|| src.get("cards")).cloned().unwrap_or(Value::Null);
            match raw_ans {
                Value::Array(a) => {
                    for item in a {
                        if let Some(arr) = item.as_array() {
                            let l = arr.first().and_then(|x| x.as_str()).unwrap_or("").to_string();
                            let r = arr.get(1).and_then(|x| x.as_str()).unwrap_or("").to_string();
                            if !l.is_empty() { push_pair(l, r); }
                        } else if let Some(_o) = item.as_object() {
                            let l = get_str(&item, &["left", "from", "question", "prompt", "item", "q"]);
                            let r = get_str(&item, &["right", "to", "answer", "match", "label", "a"]);
                            if !l.is_empty() { push_pair(l, r); }
                        } else if let Some(s) = item.as_str() {
                            let parts: Vec<&str> = s.splitn(2, ['=', '→', '>', ':', '：']).collect();
                            if parts.len() == 2 { push_pair(parts[0].trim().to_string(), parts[1].trim().to_string()); }
                        }
                    }
                }
                Value::Object(o) => {
                    for (k, v) in o {
                        let r = v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string());
                        push_pair(k.clone(), r);
                    }
                }
                Value::String(s) => {
                    for part in s.split([';', '；', '\n', ',', '，']) {
                        let parts: Vec<&str> = part.splitn(2, ['=', '→', '>', ':', '：']).collect();
                        if parts.len() == 2 { push_pair(parts[0].trim().to_string(), parts[1].trim().to_string()); }
                    }
                }
                _ => {}
            }
            json!({"pairs": pairs})
        }
        "order" => {
            let items: Vec<String> = interaction
                .get("items")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let raw_ans = src.get("order").or_else(|| src.get("answer")).or_else(|| src.get("sequence")).or_else(|| src.get("items")).cloned().unwrap_or(Value::Null);
            let mut out: Vec<String> = Vec::new();
            match raw_ans {
                Value::Array(a) => {
                    for x in a {
                        if let Some(s) = x.as_str() {
                            out.push(s.trim().to_string());
                        } else if let Some(n) = x.as_u64() {
                            if let Some(it) = items.get(n as usize) {
                                out.push(it.clone());
                            }
                        }
                    }
                }
                Value::String(s) => {
                    for part in s.split(['→', '>', ',', '，', '、', ';', '；']) {
                        let t = part.trim();
                        if !t.is_empty() {
                            out.push(t.to_string());
                        }
                    }
                }
                _ => {}
            }
            json!({"order": out})
        }
        "speak" => {
            let mut rubric = string_list(&src, &["rubric", "criteria", "key_points", "keyPoints"]);
            if rubric.is_empty() {
                if let Some(s) = src.get("reference_answer").or_else(|| src.get("answer")).and_then(|x| x.as_str()) {
                    if !s.trim().is_empty() {
                        rubric.push(short(s, 80));
                    }
                }
            }
            if rubric.is_empty() {
                rubric.push("是否完成朗读/口述材料并达到要点".into());
            }
            json!({"rubric": rubric})
        }
        "canvas" => {
            let mut rubric = string_list(&src, &["rubric", "criteria", "key_points", "keyPoints"]);
            if rubric.is_empty() {
                if let Some(s) = src.get("reference_answer").or_else(|| src.get("answer")).and_then(|x| x.as_str()) {
                    if !s.trim().is_empty() {
                        rubric.push(short(s, 80));
                    }
                }
            }
            if rubric.is_empty() {
                rubric.push("是否完成题目要求并给出具体、可检查的作答".into());
            }
            json!({"rubric": rubric})
        }
        _ => {
            let mut key_points = string_list(&src, &["key_points", "keyPoints", "criteria", "rubric"]);
            let reference = get_str(&src, &["reference_answer", "referenceAnswer", "answer", "model_answer"]);
            let mut rubric = string_list(&src, &["rubric", "criteria"]);
            if key_points.is_empty() && !reference.is_empty() {
                key_points.push(short(&reference, 80));
            }
            if rubric.is_empty() {
                rubric = key_points.clone();
            }
            let mut key_points = key_points;
            let mut rubric = rubric;
            if key_points.is_empty() && reference.is_empty() && rubric.is_empty() {
                key_points.push("切题作答".into());
                key_points.push("给出具体步骤或结论".into());
                rubric.push("是否切题并给出具体、可检查的作答".into());
            }
            json!({
                "key_points": key_points,
                "reference_answer": reference,
                "rubric": rubric
            })
        }
    }
}

fn infer_verifier(itype: &str, answer_key: &Value, explicit: &str) -> String {
    if !explicit.trim().is_empty() {
        return explicit.trim().to_string();
    }
    match itype {
        "board" => {
            let has_extra = answer_key
                .get("points")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().any(|p| p.get("side").is_some() || p.get("type").is_some()))
                .unwrap_or(false)
                || answer_key
                    .get("moves")
                    .and_then(|x| x.as_array())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
            if has_extra { "board-v2".into() } else { "board-v1".into() }
        }
        "choice" => "choice-v1".into(),
        "order" => "order-v1".into(),
        "match" => "match-v1".into(),
        "table" => "table-v1".into(),
        "speak" => "speak-v1".into(),
        "regions" => "regions-v1".into(),
        "canvas" => "canvas-v1".into(),
        "code" => "code-v1".into(),
        _ => "rubric-v1".into(),
    }
}

/// Normalize arbitrary model output or legacy data into a canonical ArtboardDoc.
pub fn normalize_doc(raw: &Value) -> Value {
    let legacy = raw.get("_legacy").and_then(|x| x.as_bool()).unwrap_or(false);
    let mut content_val = raw
        .get("content")
        .or_else(|| raw.get("look"))
        .or_else(|| raw.get("components"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    if let Some(s) = content_val.as_str() {
        content_val = json!([{"type": "markdown", "text": s}]);
    } else if content_val.is_object() {
        content_val = json!([content_val]);
    }
    let mut content_arr = content_val.as_array().cloned().unwrap_or_default();

    let raw_inter = raw
        .get("interaction")
        .or_else(|| raw.get("answer_control"))
        .or_else(|| raw.get("control"))
        .cloned()
        .unwrap_or_else(|| json!({"type": "text"}));

    // Resolve shared scene before components / interaction normalization.
    let mut scene = raw.get("scene").cloned().unwrap_or(Value::Null);
    let raw_itype = raw_inter.get("type").and_then(|x| x.as_str()).unwrap_or("").to_ascii_lowercase();
    if scene.is_null() || scene.get("kind").is_none() {
        // Try to lift inline board/regions/canvas fields from interaction or content.
        let inline = if raw_itype == "board"
            && (raw_inter.get("pieces").is_some()
                || raw_inter.get("pieceTypes").is_some()
                || raw_inter.get("size").is_some()
                || raw_inter.get("w").is_some())
        {
            Some(("board", raw_inter.clone()))
        } else if raw_itype == "regions" && raw_inter.get("regions").is_some() {
            Some(("regions", raw_inter.clone()))
        } else if raw_itype == "canvas" {
            Some(("canvas", raw_inter.clone()))
        } else {
            None
        };
        if let Some((kind, val)) = inline {
            scene = match kind {
                "board" => normalize_board_scene(&val),
                "regions" => normalize_regions_scene(&val),
                _ => normalize_canvas_scene(&val),
            };
        } else {
            for comp in &content_arr {
                let ct = comp.get("type").and_then(|x| x.as_str()).unwrap_or("");
                if ct == "board" && (comp.get("pieces").is_some() || comp.get("pieceTypes").is_some() || comp.get("size").is_some()) {
                    let src = comp.get("scene").unwrap_or(comp);
                    scene = normalize_board_scene(src);
                    break;
                }
                if ct == "regions" && comp.get("regions").is_some() {
                    let src = comp.get("scene").unwrap_or(comp);
                    scene = normalize_regions_scene(src);
                    break;
                }
                if ct == "canvas" && comp.get("scene").is_some() {
                    scene = normalize_canvas_scene(&comp["scene"]);
                    break;
                }
            }
        }
    }
    if !scene.is_null() && scene.get("kind").is_none() {
        let k = raw_inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
        scene = match k {
            "regions" => normalize_regions_scene(&scene),
            "canvas" => normalize_canvas_scene(&scene),
            _ => normalize_board_scene(&scene),
        };
    }
    if !scene.is_null() {
        let kind = scene.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        scene = match kind {
            "board" => normalize_board_scene(&scene),
            "regions" => normalize_regions_scene(&scene),
            "canvas" => normalize_canvas_scene(&scene),
            _ => scene,
        };
    }

    let interaction = normalize_interaction(&raw_inter, &scene);
    let itype = interaction.get("type").and_then(|x| x.as_str()).unwrap_or("text").to_string();

    // Cross-primitive tolerance: canvas interaction with a board/regions reference
    // scene keeps the visual as a reference component and synthesizes a canvas scene.
    if itype == "canvas" && scene.get("kind").and_then(|x| x.as_str()) != Some("canvas") {
        if scene.get("kind").and_then(|x| x.as_str()) == Some("board") {
            let has_board = content_arr.iter().any(|c| c.get("type").and_then(|x| x.as_str()) == Some("board"));
            if !has_board {
                content_arr.insert(0, json!({"type": "board", "scene": scene.clone(), "caption": ""}));
            }
        } else if scene.get("kind").and_then(|x| x.as_str()) == Some("regions") {
            let has_regions = content_arr.iter().any(|c| c.get("type").and_then(|x| x.as_str()) == Some("regions"));
            if !has_regions {
                content_arr.insert(0, json!({"type": "regions", "scene": scene.clone(), "caption": ""}));
            }
        }
        let mut csrc = raw_inter.clone();
        if csrc.get("width").is_none() && csrc.get("w").is_none() {
            csrc["width"] = json!(480);
            csrc["height"] = json!(360);
        }
        if csrc.get("backgroundSvg").is_none() {
            csrc["backgroundSvg"] = json!("");
        }
        scene = normalize_canvas_scene(&csrc);
    }
    // If regions interaction lost its scene but content has an svg + regions, lift it.
    if itype == "regions" && scene.get("kind").and_then(|x| x.as_str()) != Some("regions") {
        let mut lifted: Option<Value> = None;
        for comp in &content_arr {
            let ct = comp.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if ct == "regions" {
                if let Some(sc) = comp.get("scene") {
                    let cand = normalize_regions_scene(sc);
                    if cand.get("regions").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
                        lifted = Some(cand);
                        break;
                    }
                }
                if comp.get("regions").is_some() {
                    let cand = normalize_regions_scene(comp);
                    if cand.get("regions").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
                        lifted = Some(cand);
                        break;
                    }
                }
            }
        }
        if lifted.is_none() {
            for comp in &content_arr {
                if comp.get("type").and_then(|x| x.as_str()) == Some("svg") {
                    let svg = comp.get("svg").and_then(|x| x.as_str()).unwrap_or("");
                    let w = attr_number(svg, "width").unwrap_or(480.0);
                    let h = attr_number(svg, "height").unwrap_or(320.0);
                    let mut rs = json!({});
                    if let Some(r) = raw_inter.get("regions") {
                        rs["regions"] = r.clone();
                    } else if let Some(r) = comp.get("regions") {
                        rs["regions"] = r.clone();
                    }
                    rs["backgroundSvg"] = json!(svg);
                    rs["width"] = json!(w);
                    rs["height"] = json!(h);
                    let cand = normalize_regions_scene(&rs);
                    if cand.get("regions").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
                        lifted = Some(cand);
                        break;
                    }
                }
            }
        }
        if let Some(sc) = lifted {
            scene = sc;
        }
    }

    // Answer key may live at answer_key/answer/expected inside interaction.
    let ak_raw = raw
        .get("answer_key")
        .or_else(|| raw.get("answerKey"))
        .or_else(|| raw.get("expected"))
        .or_else(|| raw_inter.get("answer_key"))
        .or_else(|| raw_inter.get("answerKey"))
        .or_else(|| raw_inter.get("answer"))
        .cloned();
    let answer_key = normalize_answer_key(&interaction, &scene, ak_raw.as_ref());
    let mut interaction = interaction;
    match itype.as_str() {
        "board" => {
            let points = answer_key.get("points").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let has_multi = interaction.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            if !has_multi && points > 1 {
                interaction["multi"] = json!(true);
            }
            let req = interaction.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
            if req == 0 && points > 0 {
                interaction["requiredCount"] = json!(points);
            }
        }
        "choice" => {
            let multi_ans = answer_key.get("choices").is_some();
            if multi_ans {
                interaction["multi"] = json!(true);
            }
        }
        "regions" => {
            let n = answer_key.get("regions").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let multi = interaction.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            if !multi && n > 1 {
                interaction["multi"] = json!(true);
            }
            let req = interaction.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
            if req == 0 && n > 0 {
                interaction["requiredCount"] = json!(n);
            }
        }
        _ => {}
    }

    // If an order interaction references scene region IDs (e.g. c1..c10), map items and
    // answer order to the human-readable region labels so the user sees real content.
    let mut interaction = interaction;
    let mut answer_key = answer_key;
    if itype == "order" {
        let regs = scene.get("regions").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        if !regs.is_empty() {
            let label_of = |id: &str| -> Option<String> {
                regs.iter().find(|r| r.get("id").and_then(|x| x.as_str()) == Some(id))
                    .and_then(|r| r.get("label").and_then(|x| x.as_str()))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && s != id)
            };
            let items: Vec<String> = interaction.get("items").and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect()).unwrap_or_default();
            let mapped: Vec<String> = items.iter().map(|it| label_of(it).unwrap_or_else(|| it.clone())).collect();
            if mapped != items {
                interaction["items"] = json!(mapped);
                if let Some(ans) = answer_key.get("order").and_then(|x| x.as_array()).cloned() {
                    let mans: Vec<String> = ans.iter().filter_map(|x| x.as_str())
                        .map(|it| label_of(it).unwrap_or_else(|| it.to_string())).collect();
                    answer_key["order"] = json!(mans);
                }
            }
        }
        // Also map opaque A/B/C order items through a content table that lists item text.
        let items_now: Vec<String> = interaction.get("items").and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        let opaque = !items_now.is_empty() && items_now.iter().all(|it| it.chars().count() <= 2 || it.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-' || c == '_'));
        if opaque {
            let mut map: Vec<(String, String)> = Vec::new();
            for c in &content_arr {
                if let Some(rows) = c.get("rows").and_then(|x| x.as_array()) {
                    for row in rows {
                        if let Some(arr) = row.as_array() {
                            if arr.len() >= 2 {
                                let a0 = arr[0].as_str().unwrap_or("").trim().to_string();
                                let a1 = arr[1].as_str().unwrap_or("").trim().to_string();
                                if !a0.is_empty() && !a1.is_empty() {
                                    map.push((a0, a1));
                                }
                            }
                        }
                    }
                }
            }
            let resolve = |id: &str| -> Option<String> {
                map.iter().find(|(k, _)| k == id).map(|(_, v)| v.clone())
            };
            let mapped: Vec<String> = items_now.iter().map(|it| resolve(it).unwrap_or_else(|| it.clone())).collect();
            let mapped_count = mapped.iter().zip(items_now.iter()).filter(|(a, b)| a != b).count();
            if mapped_count >= items_now.len().saturating_sub(1) && mapped != items_now {
                interaction["items"] = json!(mapped);
                if let Some(ans) = answer_key.get("order").and_then(|x| x.as_array()).cloned() {
                    let mans: Vec<String> = ans.iter().filter_map(|x| x.as_str())
                        .map(|it| resolve(it).unwrap_or_else(|| it.to_string())).collect();
                    answer_key["order"] = json!(mans);
                }
            }
        }
    }

    // Drop near-duplicate overlapping regions that are not answer targets (common model glitch);
    // answers keep priority and validation still rejects two overlapping answer targets.
    if itype == "regions" {
        let ans_ids: Vec<String> = answer_key
            .get("regions")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if let Some(regs) = scene.get("regions").and_then(|x| x.as_array()).cloned() {
            let mut keep: Vec<Value> = Vec::new();
            for r in regs {
                let id = r.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let rx = r.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let ry = r.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let rw = r.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let rh = r.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let conflicts = keep.iter().any(|k| {
                    let kx = k.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let ky = k.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let kw = k.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let kh = k.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let ix = (rx + rw).min(kx + kw) - rx.max(kx);
                    let iy = (ry + rh).min(ky + kh) - ry.max(ky);
                    if ix <= 0.0 || iy <= 0.0 { return false; }
                    let inter = ix * iy;
                    let union = rw * rh + kw * kh - inter;
                    union > 0.0 && inter / union > 0.82
                });
                if conflicts && !ans_ids.contains(&id) {
                    continue;
                }
                keep.push(r);
            }
            scene["regions"] = json!(keep);
        }
    }

    // Normalize content components against the shared scene.
    let mut content: Vec<Value> = Vec::new();
    for comp in &content_arr {
        if let Some(n) = normalize_component(comp, &scene, legacy) {
            content.push(n);
        }
    }
    // Single-source consistency by construction: ensure a reference visual derived from scene exists.
    let has_type = |t: &str, list: &[Value]| list.iter().any(|c| c.get("type").and_then(|x| x.as_str()) == Some(t));
    match itype.as_str() {
        "board" if scene.get("kind").and_then(|x| x.as_str()) == Some("board") => {
            for c in content.iter_mut() {
                if c.get("type").and_then(|x| x.as_str()) == Some("board") {
                    c["scene"] = scene.clone();
                }
            }
            if !has_type("board", &content) {
                content.insert(0, json!({"type": "board", "scene": scene, "caption": ""}));
            }
        }
        "regions" if scene.get("kind").and_then(|x| x.as_str()) == Some("regions") => {
            for c in content.iter_mut() {
                if c.get("type").and_then(|x| x.as_str()) == Some("regions") {
                    c["scene"] = scene.clone();
                }
            }
            if !has_type("regions", &content) {
                content.insert(0, json!({"type": "regions", "scene": scene, "caption": ""}));
            }
        }
        "canvas" if scene.get("kind").and_then(|x| x.as_str()) == Some("canvas") => {
            let bg = scene.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
            if !bg.trim().is_empty() && !has_type("svg", &content) && !has_type("regions", &content) {
                content.insert(0, json!({"type": "svg", "svg": bg, "caption": ""}));
            }
        }
        _ => {}
    }

    // Static reference diagrams in non-regions tasks are rendered as plain SVG.
    if itype != "regions" {
        for c in content.iter_mut() {
            if c.get("type").and_then(|x| x.as_str()) == Some("regions") {
                let sc = c.get("scene").cloned().unwrap_or(Value::Null);
                let caption = c.get("caption").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let svg = regions_scene_to_svg(&sc);
                *c = json!({"type": "svg", "svg": normalize_svg(&svg), "caption": caption});
            }
        }
    }

    // Auto-align a stale requiredCount to the actual answer count (common off-by-one model glitch);
    // the task text can still be judged separately, but a valid answer/key should not fall back.
    {
        let ans_n = match itype.as_str() {
            "board" => answer_key.get("points").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            "regions" => answer_key.get("regions").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            "order" => answer_key.get("order").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            _ => 0,
        };
        if ans_n > 0 {
            let req = interaction.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
            if req > 0 && req != ans_n as u64 {
                interaction["requiredCount"] = json!(ans_n);
            }
            if ans_n > 1 && interaction.get("multi").and_then(|x| x.as_bool()) == Some(false) {
                interaction["multi"] = json!(true);
            }
        }
    }

    let verifier_explicit = get_str(raw, &["verifier"]);
    let verifier = infer_verifier(&itype, &answer_key, &verifier_explicit);

    let task = {
        let t = get_str(raw, &["task", "question", "prompt_text"]);
        short(&t, 220)
    };
    let difficulty = {
        let d = get_str(raw, &["difficulty"]);
        if d.is_empty() { "medium".to_string() } else { d }
    };
    let design_title = {
        let t = raw.get("design").and_then(|d| d.get("title")).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if t.is_empty() { get_str(raw, &["title"]) } else { t }
    };
    let design_source = {
        let t = raw.get("design").and_then(|d| d.get("source")).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if t.is_empty() { get_str(raw, &["source"]) } else { t }
    };
    let preserve_design = |key: &str| -> Option<Value> {
        raw.get("design").and_then(|d| d.get(key)).cloned()
    };
    let mut doc = json!({
        "schema_version": SCHEMA_VERSION,
        "task": task,
        "design": {
            "title": design_title,
            "source": design_source,
            "difficulty": difficulty
        },
        "content": content,
        "interaction": interaction,
        "answer_key": answer_key,
        "verifier": verifier
    });
    if let Some(v) = preserve_design("item") { doc["design"]["item"] = v; }
    if let Some(v) = preserve_design("goal") { doc["design"]["goal"] = v; }
    if let Some(v) = preserve_design("direction") { doc["design"]["direction"] = v; }
    if !scene.is_null() && matches!(itype.as_str(), "board" | "regions" | "canvas") {
        doc["scene"] = scene;
    }
    if let Some(g) = raw.get("generation") {
        doc["generation"] = g.clone();
    }
    if legacy {
        doc["_legacy"] = json!(true);
    }
    if let Some(d) = raw.get("degraded").and_then(|x| x.as_bool()) {
        doc["degraded"] = json!(d);
    }
    doc
}

/// Convert legacy round data (look_html + control) into an ArtboardDoc for old
/// pending/md/export/UI compatibility. Static HTML stays non-interactive.
pub fn from_legacy(look_html: &str, control: &Value) -> Value {
    let control = control.as_object().map(|_| control.clone()).unwrap_or_else(|| json!({"type": "text"}));
    let ctype = control.get("type").and_then(|x| x.as_str()).unwrap_or("text");
    let mut content: Vec<Value> = Vec::new();
    if !look_html.trim().is_empty() {
        content.push(json!({"type": "html", "html": look_html, "legacy": true}));
    }
    let mut scene = Value::Null;
    let mut inter = json!({"type": "text"});
    let mut ak = json!({});
    match ctype {
        "board" => {
            let size = control.get("size").and_then(|x| x.as_u64()).unwrap_or(5).clamp(2, 19);
            let mut pieces = Vec::new();
            let mut ptypes: Vec<Value> = Vec::new();
            if let Some(arr) = control.get("stones").and_then(|x| x.as_array()) {
                for s in arr {
                    if let Some(a) = s.as_array() {
                        let r = a.first().and_then(|x| x.as_u64()).unwrap_or(0);
                        let c = a.get(1).and_then(|x| x.as_u64()).unwrap_or(0);
                        let col = a.get(2).and_then(|x| x.as_str()).unwrap_or("b");
                        let typ = if col == "w" || col == "white" { "white" } else { "black" };
                        if !ptypes.iter().any(|p| p["id"].as_str() == Some(typ)) {
                            let color = if typ == "white" { "#F5F7F8" } else { "#1B2026" };
                            ptypes.push(json!({
                                "id": typ, "label": if typ == "white" { "白" } else { "黑" },
                                "side": typ, "shape": "circle", "color": color,
                                "stroke": if typ == "white" { "#B7C1CA" } else { "#58616D" }, "glyph": ""
                            }));
                        }
                        pieces.push(json!({"x": c, "y": r, "type": typ, "side": typ}));
                    }
                }
            }
            if ptypes.is_empty() {
                ptypes.push(json!({"id":"black","label":"黑","side":"black","shape":"circle","color":"#1B2026","stroke":"#58616D","glyph":""}));
            }
            scene = json!({
                "kind": "board", "w": size, "h": size, "shape": "grid", "theme": "wood",
                "placement": "intersection", "pieceTypes": ptypes, "pieces": pieces,
                "stars": [], "sides": [], "showCoords": true, "caption": ""
            });
            let multi = control.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            let points = normalize_points(control.get("answer"));
            inter = json!({
                "type": "board", "mode": "mark", "sides": [], "canPickSides": false,
                "defaultSide": "", "occupiedPolicy": "block", "multi": multi,
                "requiredCount": points.len()
            });
            ak = json!({"points": points});
            content.push(json!({"type": "board", "scene": scene, "caption": ""}));
        }
        "choice" => {
            let options = string_list(&control, &["options"]);
            let multi = control.get("answer").map(|a| a.is_array()).unwrap_or(false);
            inter = json!({"type": "choice", "options": options, "multi": multi});
            ak = normalize_answer_key(&inter, &json!({}), control.get("answer"));
        }
        _ => {
            inter = json!({"type": "text", "placeholder": "", "multiline": true});
            ak = json!({"key_points": [], "reference_answer": "", "rubric": []});
        }
    }
    normalize_doc(&json!({
        "_legacy": true,
        "schema_version": SCHEMA_VERSION,
        "task": "",
        "content": content,
        "scene": if scene.is_null() { Value::Null } else { scene },
        "interaction": inter,
        "answer_key": ak
    }))
}

/// Legacy wire control mirror (for old UI/report/coach paths). Also carries the doc
/// under `artboard_doc` so local verification/leak checks can see full answer keys.
pub fn legacy_control(doc: &Value) -> Value {
    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({"type":"text"}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("text");
    let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));
    let mut out = match itype {
        "board" => {
            let scene = doc.get("scene").cloned().unwrap_or_else(|| json!({}));
            let w = scene.get("w").and_then(|x| x.as_u64()).unwrap_or(9);
            let h = scene.get("h").and_then(|x| x.as_u64()).unwrap_or(w);
            let pts: Vec<Value> = ak
                .get("points")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|p| {
                            Some(json!([p.get("x")?.as_u64()?, p.get("y")?.as_u64()?]))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let stones: Vec<Value> = scene
                .get("pieces")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|p| {
                            let x = p.get("x")?.as_u64()?;
                            let y = p.get("y")?.as_u64()?;
                            let side = p.get("side").and_then(|s| s.as_str()).unwrap_or("");
                            let typ = p.get("type").and_then(|s| s.as_str()).unwrap_or("");
                            let short = if side == "white" || typ == "white" { "w" } else if side == "black" || typ == "black" { "b" } else { "b" };
                            Some(json!([y, x, short]))
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "type": "board",
                "size": w.max(h),
                "w": w, "h": h,
                "stones": stones,
                "answer": pts,
                "multi": inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false),
                "interaction": inter
            })
        }
        "choice" => {
            let options = inter.get("options").cloned().unwrap_or_else(|| json!([]));
            let ans = if let Some(c) = ak.get("choice").and_then(|x| x.as_str()) {
                json!(c)
            } else if let Some(cs) = ak.get("choices") {
                cs.clone()
            } else {
                json!("")
            };
            json!({"type": "choice", "options": options, "answer": ans})
        }
        "regions" => json!({
            "type": "text",
            "regions": ak.get("regions").cloned().unwrap_or_else(|| json!([])),
            "interaction": inter
        }),
        "code" => json!({"type": "text", "interaction": inter, "language": inter.get("language")}),
        "canvas" => json!({"type": "text", "interaction": inter}),
        _ => json!({"type": "text", "interaction": inter}),
    };
    out["artboard_doc"] = doc.clone();
    out
}

pub fn doc_task(doc: &Value) -> String {
    doc.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

// ---------------------------------------------------------------- validation

fn component_visible_text(c: &Value, out: &mut Vec<String>) {
    let typ = c.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut push = |s: &str| {
        let t = s.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    };
    match typ {
        "markdown" => push(c.get("text").and_then(|x| x.as_str()).unwrap_or("")),
        "callout" => {
            push(c.get("title").and_then(|x| x.as_str()).unwrap_or(""));
            push(c.get("text").and_then(|x| x.as_str()).unwrap_or(""));
        }
        "table" => {
            if let Some(h) = c.get("headers").and_then(|x| x.as_array()) {
                for x in h {
                    push(x.as_str().unwrap_or(""));
                }
            }
            if let Some(rows) = c.get("rows").and_then(|x| x.as_array()) {
                for row in rows {
                    if let Some(r) = row.as_array() {
                        for x in r {
                            push(x.as_str().unwrap_or(""));
                        }
                    }
                }
            }
            push(c.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
        }
        "svg" => {
            let svg = c.get("svg").and_then(|x| x.as_str()).unwrap_or("");
            push(&plain_from_markup(svg));
            push(c.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
        }
        "board" => {
            push(c.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
            if let Some(sc) = c.get("scene") {
                push(sc.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
            }
        }
        "regions" => {
            push(c.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
        }
        "canvas" => {
            push(c.get("caption").and_then(|x| x.as_str()).unwrap_or(""));
            if let Some(sc) = c.get("scene") {
                push(sc.get("prompt").and_then(|x| x.as_str()).unwrap_or(""));
            }
        }
        "html" => {
            push(&plain_from_markup(c.get("html").and_then(|x| x.as_str()).unwrap_or("")));
        }
        _ => {}
    }
}

fn plain_from_markup(html: &str) -> String {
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

fn visible_text(doc: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(a) = doc.get("content").and_then(|x| x.as_array()) {
        for c in a {
            component_visible_text(c, &mut parts);
        }
    }
    parts.join("\n")
}

fn fold_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c })
        .collect()
}

fn parse_cn_number(token: &str) -> Option<usize> {
    let t = token.trim();
    if let Ok(n) = t.parse::<usize>() {
        return Some(n);
    }
    let map = |c: char| -> Option<usize> {
        match c {
            '零' => Some(0), '一' => Some(1), '二' | '两' => Some(2), '三' => Some(3),
            '四' => Some(4), '五' => Some(5), '六' => Some(6), '七' => Some(7),
            '八' => Some(8), '九' => Some(9), '十' => Some(10), _ => None,
        }
    };
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() || chars.len() > 3 {
        return None;
    }
    if chars.len() == 1 {
        return map(chars[0]);
    }
    if chars.len() == 2 {
        if chars[0] == '十' {
            return map(chars[1]).map(|n| 10 + n);
        }
        if chars[1] == '十' {
            return map(chars[0]).map(|n| n * 10);
        }
        return None;
    }
    if chars[1] == '十' {
        let a = map(chars[0])?;
        let b = map(chars[2])?;
        return Some(a * 10 + b);
    }
    None
}

/// Extract an explicitly claimed answer count from task phrasing such as "共五处" or "标出3个点".
fn task_claimed_count(task: &str) -> Option<usize> {
    let quant = ['处', '个', '点', '条', '枚', '颗', '空', '项', '格', '步', '组', '种'];
    let chars: Vec<char> = task.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let skip = if chars[i] == '共' {
            1usize
        } else if i + 2 <= chars.len() && (chars[i] == '一' || chars[i] == '总') && chars[i + 1] == '共' {
            2usize
        } else {
            i += 1;
            continue;
        };
        let mut j = i + skip;
        while j < chars.len() && chars[j].is_whitespace() { j += 1; }
        let ns = j;
        while j < chars.len() && (chars[j].is_ascii_digit() || "零一二两三四五六七八九十".contains(chars[j])) { j += 1; }
        if j > ns {
            let tok: String = chars[ns..j].iter().collect();
            if let Some(n) = parse_cn_number(&tok) {
                let mut q = j;
                while q < chars.len() && chars[q].is_whitespace() { q += 1; }
                if q < chars.len() && quant.contains(&chars[q]) {
                    return Some(n);
                }
            }
        }
        i += 1;
    }
    None
}

fn coord_label(x: u64, y: u64) -> String {
    if x < 26 {
        format!("{}{}", (b'A' + x as u8) as char, y + 1)
    } else {
        format!("({},{})", y, x)
    }
}

fn near_contains(needle: &str, text: &str) -> bool {
    let n: Vec<char> = needle.chars().collect();
    let t: Vec<char> = text.chars().collect();
    if n.is_empty() || t.len() < n.len() {
        return false;
    }
    if n.len() >= 4 {
        for w in t.windows(n.len()) {
            let same = w.iter().zip(n.iter()).filter(|(a, b)| a == b).count();
            if same as f64 / n.len() as f64 >= 0.88 {
                return true;
            }
        }
    }
    false
}

/// Answer-related needles for leakage checks (also used by hint/review sanitizers).
pub fn answer_needles(doc: &Value, include_board_coords: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));
    let mut add = |s: String| {
        let t = s.trim().to_string();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    };
    match itype {
        "board" => {
            if include_board_coords {
                if let Some(a) = ak.get("points").and_then(|x| x.as_array()) {
                    for p in a {
                        let x = p.get("x").and_then(|v| v.as_u64());
                        let y = p.get("y").and_then(|v| v.as_u64());
                        if let (Some(x), Some(y)) = (x, y) {
                            add(coord_label(x, y));
                            add(format!("({},{})", y, x));
                        }
                    }
                }
                if let Some(a) = ak.get("moves").and_then(|x| x.as_array()) {
                    for m in a {
                        for k in ["from", "to"] {
                            if let Some(p) = m.get(k) {
                                let x = p.get("x").and_then(|v| v.as_u64());
                                let y = p.get("y").and_then(|v| v.as_u64());
                                if let (Some(x), Some(y)) = (x, y) {
                                    add(coord_label(x, y));
                                }
                            }
                        }
                    }
                }
            }
        }
        "choice" => {
            if let Some(opts) = inter.get("options").and_then(|x| x.as_array()) {
                for o in opts {
                    if let Some(s) = o.as_str() {
                        add(s.to_string());
                    }
                }
            }
            if let Some(c) = ak.get("choice").and_then(|x| x.as_str()) {
                add(c.to_string());
            }
            if let Some(cs) = ak.get("choices").and_then(|x| x.as_array()) {
                for c in cs {
                    if let Some(s) = c.as_str() {
                        add(s.to_string());
                    }
                }
            }
        }
        "regions" => {
            if let Some(a) = ak.get("regions").and_then(|x| x.as_array()) {
                for r in a {
                    if let Some(s) = r.as_str() {
                        add(s.to_string());
                    }
                }
            }
        }
        "order" => {
            if let Some(a) = ak.get("order").and_then(|x| x.as_array()) {
                let parts: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
                let joined = parts.join("");
                if joined.chars().count() >= 4 {
                    add(joined);
                    for sep in ["、", "，", ",", "→", " ", "->"] {
                        add(parts.join(sep));
                    }
                }
            }
        }
        "speak" => {
            if let Some(r) = ak.get("reference_answer").and_then(|x| x.as_str()) {
                if r.chars().count() >= 6 {
                    add(r.to_string());
                }
            }
        }
        "text" | "code" | "canvas" => {
            // Open-ended rubric criteria describe grading dimensions, not a secret answer;
            // only an explicit reference answer (if provided) is a leakage needle.
            if let Some(r) = ak.get("reference_answer").and_then(|x| x.as_str()) {
                if r.chars().count() >= 6 {
                    add(r.to_string());
                }
            }
        }
        _ => {}
    }
    out
}

pub fn text_leaks_answers(text: &str, doc: &Value) -> bool {
    let folded = fold_text(text);
    for n in answer_needles(doc, true) {
        let f = fold_text(&n);
        if f.chars().count() < 2 {
            continue;
        }
        if folded.contains(&f) || (f.chars().count() >= 4 && near_contains(&f, &folded)) {
            return true;
        }
    }
    let phrases = ["正确答案", "正确选项", "应该选", "正确落子", "正解是", "答案就是"];
    if phrases.iter().any(|p| text.contains(p)) {
        return true;
    }
    false
}

/// 结构化泄漏报告（供 agent 工具 check_leak / validate_artboard 与 QA 使用）。
/// 只检查学生可见内容（content 组件可见文字 + task + placeholder/starter/prompt + region label），
/// 不把隐藏的 answer_key 本身当泄漏。
pub fn leak_report(doc: &Value, student_view: bool) -> Value {
    let mut parts: Vec<String> = Vec::new();
    if let Some(a) = doc.get("content").and_then(|x| x.as_array()) {
        for c in a {
            component_visible_text(c, &mut parts);
        }
    }
    let task = doc_task(doc);
    if !task.trim().is_empty() {
        parts.push(task);
    }
    if let Some(inter) = doc.get("interaction") {
        for k in ["placeholder", "starter", "prompt"] {
            if let Some(s) = inter.get(k).and_then(|x| x.as_str()) {
                if !s.trim().is_empty() {
                    parts.push(s.to_string());
                }
            }
        }
    }
    if let Some(regs) = doc.get("scene").and_then(|s| s.get("regions")).and_then(|x| x.as_array()) {
        for r in regs {
            if let Some(l) = r.get("label").and_then(|x| x.as_str()) {
                if !l.trim().is_empty() {
                    parts.push(l.to_string());
                }
            }
        }
    }
    let visible = parts.join("\n");
    let folded = fold_text(&visible);
    let mut hits: Vec<String> = Vec::new();
    for n in answer_needles(doc, true) {
        let f = fold_text(&n);
        if f.chars().count() < 2 {
            continue;
        }
        if folded.contains(&f) || (f.chars().count() >= 4 && near_contains(&f, &folded)) {
            let label = short(&n, 60);
            if !hits.contains(&label) {
                hits.push(label);
            }
            if hits.len() >= 8 {
                break;
            }
        }
    }
    let phrase_list = ["正确答案", "正确选项", "应该选", "正确落子", "正解是", "答案就是"];
    let phrase_hits: Vec<String> = phrase_list
        .iter()
        .filter(|p| visible.contains(**p))
        .map(|p| p.to_string())
        .collect();
    let mut codes: Vec<String> = Vec::new();
    for i in validate_doc(doc) {
        let leakish = i.code.contains("leak")
            || i.code.contains("trivial")
            || i.code == "region_label_leak"
            || i.code == "answer_trivial_all";
        if leakish && !codes.contains(&i.code) {
            codes.push(i.code);
        }
    }
    let leak = !hits.is_empty() || !phrase_hits.is_empty() || !codes.is_empty();
    json!({
        "student_view": student_view,
        "leak": leak,
        "hits": hits,
        "phrase_hits": phrase_hits,
        "validation_issue_codes": codes,
        "visible_chars": visible.chars().count()
    })
}

/// Deterministically strip content components / placeholders that literally leak the answer
/// for non-spatial interactions (text/code/table/order/match/speak). Returns None if nothing changed.
pub fn auto_redact_leak(doc: &Value) -> Option<Value> {
    let inter = doc.get("interaction")?;
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if matches!(itype, "board" | "canvas") {
        return None;
    }
    let mut needles: Vec<String> = answer_needles(doc, true);
    if let Some(cells) = doc.get("answer_key").and_then(|x| x.get("cells")).and_then(|x| x.as_array()) {
        for c in cells {
            if let Some(v) = c.get("value").and_then(|x| x.as_str()) {
                if v.trim().chars().count() >= 2 {
                    needles.push(v.trim().to_string());
                }
            }
        }
    }
    let phrases = ["正确答案", "正确选项", "应该选", "正确落子", "正解是", "答案就是"];
    let task_now = doc_task(doc);
    let recall_task = ["默写", "写出", "列出", "按顺序写出", "按顺序列出"].iter().any(|k| task_now.contains(k))
        && !["根据下表", "根据表格", "观察下表", "读表", "阅读表格", "如下表", "见下表"].iter().any(|k| task_now.contains(k));
    let leaks_text = |text: &str| -> bool {
        let folded = fold_text(text);
        for n in &needles {
            let f = fold_text(n);
            if f.chars().count() >= 2 && (folded.contains(&f) || (f.chars().count() >= 4 && near_contains(&f, &folded))) {
                return true;
            }
        }
        phrases.iter().any(|p| text.contains(p))
    };
    let mut changed = false;
    let mut new_content: Vec<Value> = Vec::new();
    if let Some(content) = doc.get("content").and_then(|x| x.as_array()) {
        let region_answer_labels: Vec<String> = if itype == "regions" {
            let ans_ids: Vec<String> = doc.get("answer_key").and_then(|a| a.get("regions")).and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            doc.get("scene").and_then(|s| s.get("regions")).and_then(|x| x.as_array())
                .map(|a| a.iter().filter(|r| ans_ids.contains(&r.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string()))
                    .filter_map(|r| r.get("label").and_then(|x| x.as_str()).map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty()).collect())
                .unwrap_or_default()
        } else { Vec::new() };
        let match_pairs: Vec<Value> = if itype == "match" {
            doc.get("answer_key").and_then(|a| a.get("pairs")).and_then(|x| x.as_array()).cloned().unwrap_or_default()
        } else { Vec::new() };
        for c in content {
            let ctype = c.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if itype == "match" && ctype == "table" && !match_pairs.is_empty() {
                let rowtxt = serde_json::to_string(c).unwrap_or_default().to_ascii_lowercase();
                if match_pairs.iter().all(|p| {
                    let l = p.get("left").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                    let r = p.get("right").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                    !l.is_empty() && !r.is_empty() && rowtxt.contains(&l) && rowtxt.contains(&r)
                }) {
                    changed = true;
                    continue;
                }
            }
            if itype == "regions" && region_answer_labels.len() >= 2 && ctype == "table" {
                let mut ttexts: Vec<String> = Vec::new();
                component_visible_text(c, &mut ttexts);
                let tbody: String = ttexts.join("").chars().filter(|c| !c.is_whitespace()).collect();
                let hits = region_answer_labels.iter().filter(|l| {
                    let f: String = l.chars().filter(|c| !c.is_whitespace()).collect();
                    f.chars().count() >= 2 && tbody.contains(&f)
                }).count();
                if hits >= 2 && hits * 2 >= region_answer_labels.len() {
                    changed = true;
                    continue;
                }
            }
            if itype == "regions" && region_answer_labels.len() >= 2 {
                let mut texts: Vec<String> = Vec::new();
                component_visible_text(c, &mut texts);
                let body: String = texts.join("").chars().filter(|c| !c.is_whitespace()).collect();
                let seqs = [region_answer_labels.join("、"), region_answer_labels.join(","), region_answer_labels.join("，"), region_answer_labels.join(" "), region_answer_labels.join("")];
                if seqs.iter().any(|sq| {
                    let f: String = sq.chars().filter(|c| !c.is_whitespace()).collect();
                    f.chars().count() >= 2 && body.contains(&f)
                }) {
                    changed = true;
                    continue;
                }
            }
            if recall_task && ctype == "table" {
                let rows = c.get("rows").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                if rows >= 3 {
                    changed = true;
                    continue;
                }
            }
            let mut texts: Vec<String> = Vec::new();
            component_visible_text(c, &mut texts);
            if leaks_text(&texts.join("\n")) {
                changed = true;
                continue;
            }
            new_content.push(c.clone());
        }
    }
    if new_content.is_empty() && changed {
        new_content.push(json!({
            "type": "callout",
            "tone": "info",
            "title": "作答提示",
            "text": "请独立回忆或推导后作答；完成后按题目要求逐项检查。"
        }));
    }
    let mut out = doc.clone();
    if changed {
        out["content"] = json!(new_content);
    }
    if let Some(obj) = out.get_mut("interaction").and_then(|x| x.as_object_mut()) {
        for k in ["placeholder", "starter", "prompt"] {
            if let Some(sv) = obj.get(k).and_then(|x| x.as_str()).map(|x| x.to_string()) {
                let example_like = sv.chars().count() > 28
                    || (sv.matches('（').count() + sv.matches('(').count() >= 2)
                    || (sv.matches('、').count() >= 2)
                    || sv.contains("例如") || sv.contains("示例") || sv.contains("比如");
                let answerish = (k != "prompt")
                    && (sv.chars().any(|c| c.is_ascii_digit()) || sv.contains('=') || sv.contains('→') || example_like);
                if leaks_text(&sv) || answerish {
                    obj.insert(k.to_string(), json!(""));
                    changed = true;
                }
            }
        }
    }
    if changed {
        Some(normalize_doc(&out))
    } else {
        None
    }
}

pub fn validate_doc(doc: &Value) -> Vec<DocIssue> {
    let mut issues: Vec<DocIssue> = Vec::new();
    macro_rules! push {
        ($code:expr, $msg:expr) => { issues.push(DocIssue::new($code, $msg)) };
    }
    if doc.get("schema_version").and_then(|x| x.as_str()) != Some(SCHEMA_VERSION) {
        push!("schema_version", format!("schema_version 必须是 {}", SCHEMA_VERSION));
    }
    let task = doc_task(doc);
    let legacy_flag = doc.get("_legacy").and_then(|x| x.as_bool()).unwrap_or(false);
    if task.is_empty() {
        if !legacy_flag {
            push!("task_empty", "task 不能为空");
        }
    } else if task.chars().count() > 200 {
        push!("task_too_long", "task 过长（应 ≤200 字）");
    }
    let is_degraded = doc.get("degraded").and_then(|x| x.as_bool()).unwrap_or(false);
    {
        let inter_t = doc.get("interaction").and_then(|x| x.get("type")).and_then(|x| x.as_str()).unwrap_or("");
        if !matches!(inter_t, "text" | "code" | "table" | "speak" | "order" | "canvas") && !legacy_flag && !is_degraded {
            let markers = ["并说出", "并写出", "并解释", "并说明", "并口述", "并描述", "并比较", "并回答", "并列出", "再写出", "同时写出", "然后说出", "并默写"];
            if let Some(m) = markers.iter().find(|m| task.contains(**m)) {
                push!("task_extra_output", format!("task 同时要求口头/文字输出（{}），但交互是 {}，无法被 verifier 判定；请只保留一个可判分动作或改用 text/table/choice/speak/order/match。", m, inter_t));
            }
        }
        if !legacy_flag && !is_degraded && inter_t != "canvas"
            && (task.contains("画出") || task.contains("绘制") || task.contains("画一张") || task.contains("画一幅") || task.contains("画草图"))
            && !task.contains("选出") && !task.contains("选择") && !task.contains("哪一")
        {
            push!("drawing_requires_canvas", format!("task 要求画图/绘制，但交互是 {}；请改用 canvas 画布（content 可放参考图/最小示意）", inter_t));
        }
        if !legacy_flag && !is_degraded && inter_t == "speak"
            && ["写出", "填写", "填入", "标出", "圈出", "匹配", "排序", "默写", "计算", "画出"].iter().any(|k| task.contains(k))
        {
            push!("speak_task_mismatch", "speak 只用于朗读/跟读/口述/复述；task 要求书写/标记/排序/计算时请改用 text/table/regions/board/order/match/choice");
        }
        if !legacy_flag && !is_degraded && inter_t == "speak" {
            let mi = doc.get("design").and_then(|d| d.get("item")).and_then(|x| x.as_str()).unwrap_or("");
            if ["写出", "填写", "填入", "标出", "圈出", "匹配", "排序", "默写", "计算"].iter().any(|k| mi.contains(k)) {
                push!("speak_task_mismatch", "地图项要求书写/标记/排序等输出，但交互是 speak（只能口述）；请改用 text/table/regions/board/order/match/choice");
            }
        }
        let task_visual_action = ["圈出", "标出", "点出", "选出", "连线", "圈一圈", "在图中", "在图上", "图上点", "棋盘上"].iter().any(|k| task.contains(k));
        if !legacy_flag && !is_degraded && matches!(inter_t, "board" | "regions" | "canvas" | "order")
            && !task_visual_action
            && ["填写", "填入", "输入", "写出", "写下", "写明", "记录下"].iter().any(|k| task.contains(k))
        {
            push!("task_requires_text_input", format!("task 要求填写/写出文字，但交互是 {}，无法接收文字输入；请改用 table（逐格填写）/text/match/choice，或在图区域上标出具体位置", inter_t));
        }
        if !legacy_flag && !is_degraded && matches!(inter_t, "board" | "regions") && !task_visual_action {
            let mi = doc.get("design").and_then(|d| d.get("item")).and_then(|x| x.as_str()).unwrap_or("");
            if ["说出", "写出", "列出", "默写", "解释", "朗读", "跟读", "背诵", "复述", "口述"].iter().any(|k| mi.contains(k)) {
                push!("interaction_mismatch_item", format!("地图项要求口头/文字输出，但交互是 {}；请改用 text/table/code/choice/match/order/speak，并在 content 保留参考图/表（不要用 board/regions 代替书写/口头作答）", inter_t));
            }
        }
        let writing_task = ["写出", "写下", "写一", "写两", "写三", "写一段", "造句", "起草", "作文", "翻译", "默写", "列出", "概括", "解释", "说明", "回答", "填写", "补全"].iter().any(|k| task.contains(k));
        let strong_visual = ["圈出", "点出", "连线", "在图中", "在图上", "图上", "图中", "棋盘上", "下图", "上图", "这幅", "这张"].iter().any(|k| task.contains(k));
        if !legacy_flag && !is_degraded && matches!(inter_t, "text" | "code" | "speak")
            && !(writing_task && !strong_visual)
            && ["标出", "圈出", "点出", "标注", "标记", "圈一圈", "摆出", "连线", "在图中点", "在图上点", "在棋盘上标", "在棋盘上摆"].iter().any(|k| task.contains(k))
        {
            push!("marking_requires_visual", format!("task 要求在图上标出/摆出/连线，但交互是 {}；请改用 regions/board/canvas/match 等可操作原语，或将 task 改成真正的文字说明题", inter_t));
        }
    }

    let content = doc.get("content").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if content.is_empty() {
        push!("content_empty", "content 至少需要一个教学组件");
    }
    if content.len() > 12 {
        push!("content_too_many", "content 组件过多（应 ≤12 个）");
    }
    for (i, c) in content.iter().enumerate() {
        let typ = c.get("type").and_then(|x| x.as_str()).unwrap_or("");
        match typ {
            "markdown" => {
                if c.get("text").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
                    push!("markdown_empty", format!("content[{}] markdown 文本为空", i));
                }
            }
            "callout" => {
                if c.get("text").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
                    push!("callout_empty", format!("content[{}] callout 文本为空", i));
                }
            }
            "table" => {
                let headers = c.get("headers").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                let rows = c.get("rows").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                if headers == 0 && rows.is_empty() {
                    push!("table_empty", format!("content[{}] table 没有内容", i));
                }
                if headers > 0 {
                    for (ri, row) in rows.iter().enumerate() {
                        let len = row.as_array().map(|a| a.len()).unwrap_or(0);
                        if len != headers {
                            push!("table_ragged", format!("content[{}] table 第 {} 行列数与表头不一致", i, ri + 1));
                            break;
                        }
                    }
                }
            }
            "svg" => {
                let svg = c.get("svg").and_then(|x| x.as_str()).unwrap_or("");
                if svg.trim().is_empty() {
                    push!("svg_empty", format!("content[{}] svg 为空", i));
                } else {
                    if !svg_viewbox_ok(svg) {
                        push!("svg_viewbox", format!("content[{}] svg 缺少有效 viewBox", i));
                    }
                    if svg_has_script_or_external(svg) {
                        push!("svg_unsafe", format!("content[{}] svg 含脚本/外链等不安全内容", i));
                    }
                    for g in svg_geom_issues(svg) {
                        if !g.starts_with("__shapes=") {
                            push!("svg_geometry", format!("content[{}] {}", i, g));
                        }
                    }
                    let low = svg.to_ascii_lowercase();
                    let mut idx2 = 0usize;
                    while let Some(rel) = low[idx2..].find("<path") {
                        let a = idx2 + rel;
                        let Some(gt) = svg[a..].find('>') else { break };
                        let tag = &svg[a..a + gt];
                        if !tag.to_ascii_lowercase().contains("fill=") {
                            push!("svg_path_fill", format!("content[{}] svg path 缺少 fill（可能默认填充黑色）", i));
                            break;
                        }
                        idx2 = a + gt + 1;
                    }
                }
            }
            "board" => {
                let sc = c.get("scene").cloned().unwrap_or(Value::Null);
                if sc.get("kind").and_then(|x| x.as_str()) != Some("board") {
                    push!("board_scene", format!("content[{}] board 缺少 scene", i));
                    continue;
                }
                let w = sc.get("w").and_then(|x| x.as_u64()).unwrap_or(0);
                let h = sc.get("h").and_then(|x| x.as_u64()).unwrap_or(0);
                if !(2..=40).contains(&w) || !(2..=40).contains(&h) {
                    push!("board_size", format!("content[{}] board 宽高不合法（2..40）", i));
                }
                let types = sc.get("pieceTypes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                for p in sc.get("pieces").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let x = p.get("x").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                    let y = p.get("y").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                    if x >= w || y >= h {
                        push!("board_piece_bounds", format!("content[{}] board 棋子超出棋盘范围", i));
                        break;
                    }
                    let typ = p.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if !types.iter().any(|t| t.get("id").and_then(|v| v.as_str()) == Some(typ)) {
                        push!("board_piece_type", format!("content[{}] board 棋子类型未在 pieceTypes 声明：{}", i, typ));
                        break;
                    }
                }
            }
            "regions" => {
                if c.get("scene").and_then(|s| s.get("kind")).and_then(|x| x.as_str()) != Some("regions") {
                    push!("regions_scene", format!("content[{}] regions 缺少 scene", i));
                }
            }
            "canvas" => {
                if c.get("scene").and_then(|s| s.get("kind")).and_then(|x| x.as_str()) != Some("canvas") {
                    push!("canvas_scene", format!("content[{}] canvas 缺少 scene", i));
                }
            }
            "html" => {
                if !legacy_flag {
                    push!("free_html_forbidden", format!("content[{}] 不允许自由 HTML；请改用 markdown/svg/table/callout 等受控原语", i));
                }
            }
            other => push!("component_type", format!("content[{}] 未知组件类型：{}", i, other)),
        }
    }
    // Visual domains must actually carry a visual component (never downgrade visuals to plain text).
    if !legacy_flag && !doc.get("degraded").and_then(|x| x.as_bool()).unwrap_or(false) {
        let inter_pre = doc.get("interaction").and_then(|x| x.get("type")).and_then(|x| x.as_str()).unwrap_or("");
        let has_visual = matches!(inter_pre, "board" | "regions" | "canvas") || content.iter().any(|c| {
            matches!(c.get("type").and_then(|x| x.as_str()), Some("svg") | Some("board") | Some("regions") | Some("canvas"))
        });
        if !has_visual {
            let mut all_text = task.clone();
            for c in &content {
                let mut v = Vec::new();
                component_visible_text(c, &mut v);
                all_text.push_str(&v.join(" "));
            }
            let visual_cues = ["棋盘", "棋谱", "五线谱", "乐谱", "色环", "色卡", "电路", "受力", "示意图", "照片", "图像", "坐标", "网格", "结构图", "几何", "曲线", "函数图像", "构图", "画布", "图中", "下图", "上图", "画出", "图上", "时间轴", "流程图", "键盘", "色相", "光谱", "地图", "分镜", "镜头", "指板", "琴键"];
            let writing_task = ["写出", "写下", "写一", "写两", "写三", "写一段", "造句", "起草", "作文", "翻译", "默写", "列出", "概括", "解释", "说明", "回答", "填写", "补全"].iter().any(|k| all_text.contains(k));
            let strong_visual = ["圈出", "点出", "连线", "在图中", "在图上", "图上", "图中", "棋盘上", "下图", "上图", "这幅", "这张"].iter().any(|k| all_text.contains(k));
            let softening = writing_task && !strong_visual;
            if let Some(cue) = visual_cues.iter().find(|k| all_text.contains(**k) && !(softening && matches!(**k, "画出"))) {
                if !softening {
                    push!("visual_missing", format!("题目/内容涉及视觉载体（{}），但 content 只有文字组件；请用 svg/board/regions/canvas 提供可读图/可交互视觉，或改成真正不需要图的文字题", cue));
                }
            }
        }
    }

    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));

    match itype {
        "board" => {
            let sc = doc.get("scene").cloned().unwrap_or(Value::Null);
            if sc.get("kind").and_then(|x| x.as_str()) != Some("board") {
                push!("interaction_board_scene", "board 交互缺少共享 board scene");
            }
            let w = sc.get("w").and_then(|x| x.as_u64()).unwrap_or(0);
            let h = sc.get("h").and_then(|x| x.as_u64()).unwrap_or(0);
            if !(2..=40).contains(&w) || !(2..=40).contains(&h) {
                push!("board_size", "board 宽高必须在 2..40");
            }
            let mode = inter.get("mode").and_then(|x| x.as_str()).unwrap_or("mark");
            if !matches!(mode, "place" | "mark" | "move" | "select") {
                push!("board_mode", format!("board mode 不合法：{}", mode));
            }
            let sides: Vec<String> = inter
                .get("sides")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let can_pick = inter.get("canPickSides").and_then(|x| x.as_bool()).unwrap_or(false);
            let default_side = inter.get("defaultSide").and_then(|x| x.as_str()).unwrap_or("");
            if mode == "place" && sides.is_empty() {
                push!("board_sides", "place 模式必须声明 sides（可放置的棋子方/类型）");
            }
            if can_pick && sides.len() < 2 {
                push!("board_pick_sides", "canPickSides=true 时 sides 至少需要 2 个可切换方");
            }
            if !can_pick && !default_side.is_empty() && !sides.is_empty() && !sides.iter().any(|s| s == default_side) {
                push!("board_default_side", "defaultSide 必须属于 sides");
            }
            let types = sc.get("pieceTypes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            for t in &types {
                let id = t.get("id").and_then(|x| x.as_str()).unwrap_or("");
                if id.is_empty() {
                    push!("piece_type_id", "pieceTypes 每项必须有 id");
                }
                let color = t.get("color").and_then(|x| x.as_str()).unwrap_or("");
                if !is_valid_color(color) {
                    push!("piece_type_color", format!("pieceType {} 颜色不合法：{}", id, color));
                }
                let shape = t.get("shape").and_then(|x| x.as_str()).unwrap_or("circle");
                if !matches!(shape, "circle" | "disc" | "round" | "square" | "diamond" | "triangle" | "hex" | "glyph" | "rect") {
                    push!("piece_type_shape", format!("pieceType {} shape 不合法：{}", id, shape));
                }
            }
            let pieces = sc.get("pieces").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let piece_points: Vec<(u64, u64)> = pieces
                .iter()
                .filter_map(|p| {
                    Some((p.get("x")?.as_u64()?, p.get("y")?.as_u64()?))
                })
                .collect();
            {
                let mut seen_p = std::collections::HashSet::new();
                for pt in &piece_points {
                    if !seen_p.insert(*pt) {
                        push!("board_piece_duplicate", format!("scene.pieces 在 {} 有重复棋子", coord_label(pt.0, pt.1)));
                        break;
                    }
                }
            }
            let points = ak.get("points").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let moves = ak.get("moves").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if points.is_empty() && moves.is_empty() {
                push!("answer_empty", "board 答案键 points 不能为空");
            }
            if mode == "move" && moves.is_empty() {
                push!("answer_moves", "move 模式需要 answer_key.moves（from/to）");
            }
            let mut seen: Vec<(u64, u64)> = Vec::new();
            let occ_policy = inter.get("occupiedPolicy").and_then(|x| x.as_str()).unwrap_or("block");
            let multi = inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            if !multi && points.len() > 1 {
                push!("answer_multi", "multi=false 但答案键有多个点");
            }
            if mode == "mark" && w * h > 1 && points.len() as u64 >= w * h {
                push!("answer_trivial_all", "棋盘答案覆盖了全部格子/交叉点，点全盘即对；请只考有区分度的一部分位置");
            }
            let req = inter.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
            if !points.is_empty() && req > 0 && points.len() as u64 != req {
                push!("answer_count", format!("requiredCount={} 但答案键有 {} 个点", req, points.len()));
            }
            for p in &points {
                let x = p.get("x").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                let y = p.get("y").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                if x >= w || y >= h {
                    push!("answer_bounds", format!("答案点 ({},{}) 超出棋盘 {}x{}", x, y, w, h));
                    continue;
                }
                if seen.contains(&(x, y)) {
                    push!("answer_duplicate", format!("答案点重复：{}", coord_label(x, y)));
                }
                seen.push((x, y));
                if let Some(s) = p.get("side").and_then(|v| v.as_str()) {
                    if !sides.is_empty() && !sides.iter().any(|x| x == s) {
                        push!("answer_side", format!("答案点 side={} 不在 sides 中", s));
                    }
                }
                if let Some(t) = p.get("type").and_then(|v| v.as_str()) {
                    if !types.iter().any(|pt| pt.get("id").and_then(|v| v.as_str()) == Some(t)) {
                        push!("answer_type", format!("答案点 type={} 未在 pieceTypes 声明", t));
                    }
                }
                let occupied = piece_points.contains(&(x, y));
                if occupied && occ_policy != "allow" && (mode == "mark" || mode == "place") {
                    push!("answer_occupied", format!("答案点 {} 与预置棋子重叠（{} 模式 / {}）", coord_label(x, y), mode, occ_policy));
                }
            }
            for m in &moves {
                for k in ["from", "to"] {
                    if let Some(p) = m.get(k) {
                        let x = p.get("x").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                        let y = p.get("y").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                        if x >= w || y >= h {
                            push!("answer_bounds", format!("move {} 超出棋盘", k));
                        }
                    } else {
                        push!("answer_moves", format!("move 缺少 {}", k));
                    }
                }
            }
            for m in sc.get("marks").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                let kind = m.get("kind").and_then(|x| x.as_str()).unwrap_or("ring");
                if !matches!(kind, "ring" | "dot" | "arrow" | "label" | "highlight") {
                    push!("board_mark_kind", format!("scene.marks kind 不合法：{}", kind));
                }
                let x = m.get("x").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                let y = m.get("y").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                if x >= w || y >= h {
                    push!("board_mark_bounds", format!("scene.marks 坐标 ({},{}) 超出棋盘", x, y));
                }
                if kind == "arrow" {
                    let x2 = m.get("x2").and_then(|v| v.as_u64()).unwrap_or(w);
                    let y2 = m.get("y2").and_then(|v| v.as_u64()).unwrap_or(h);
                    if x2 >= w || y2 >= h {
                        push!("board_mark_bounds", "scene.marks arrow 终点超出棋盘");
                    }
                }
            }
            // visual distinguishability for multiple sides
            let side_colors: Vec<(String, String, String)> = types
                .iter()
                .map(|t| {
                    (
                        t.get("side").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        t.get("color").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        t.get("glyph").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    )
                })
                .collect();
            for i in 0..side_colors.len() {
                for j in (i + 1)..side_colors.len() {
                    let a = &side_colors[i];
                    let b = &side_colors[j];
                    if a.0 != b.0 && a.0 != "" && b.0 != "" && a.1 == b.1 && a.2 == b.2 {
                        push!("piece_indistinguishable", format!("不同方棋子 {} 与 {} 颜色/字形完全相同，无法区分", a.0, b.0));
                    }
                }
            }
        }
        "regions" => {
            let sc = doc.get("scene").cloned().unwrap_or(Value::Null);
            if sc.get("kind").and_then(|x| x.as_str()) != Some("regions") {
                push!("interaction_regions_scene", "regions 交互缺少共享 regions scene");
            } else {
                let width = sc.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
                let height = sc.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                let bg = sc.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
                if bg.trim().is_empty() || !svg_viewbox_ok(bg) {
                    push!("regions_background", "regions scene 需要带有效 viewBox 的 backgroundSvg");
                }
                let regs = sc.get("regions").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                if regs.is_empty() {
                    push!("regions_empty", "regions 列表不能为空");
                } else if regs.len() < 2 {
                    push!("regions_count", "regions 至少需要 2 个可点区域（用 match/order/board 或增加干扰区域）");
                }
                let bg_issues = svg_geom_issues(bg);
                for gi in &bg_issues {
                    if gi.starts_with("__shapes=") {
                        let n: usize = gi.trim_start_matches("__shapes=").parse().unwrap_or(0);
                        if n == 0 && regs.len() >= 2 {
                            // A background with only a full-canvas rect/text cannot visually carry a diagram
                            // unless regions themselves are the colored options (still allowed if many colors).
                            if !bg.to_ascii_lowercase().contains("fill=\"#\"") {
                                push!("regions_background_empty", "regions 背景 SVG 没有任何图形/符号，只有底色或文字；请画出可读的图（或让背景包含真实色块/图形）");
                            }
                        }
                    } else {
                        push!("regions_background_geometry", gi.clone());
                    }
                }
                let mut ids: Vec<String> = Vec::new();
                for r in &regs {
                    let id = r.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    if id.is_empty() || ids.contains(&id) {
                        push!("region_id", "region id 必须非空且唯一");
                    }
                    ids.push(id.clone());
                    let x = r.get("x").and_then(|v| v.as_f64()).unwrap_or(-1.0);
                    let y = r.get("y").and_then(|v| v.as_f64()).unwrap_or(-1.0);
                    let w = r.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let h = r.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    if x < -1.0 || y < -1.0 || w <= 0.0 || h <= 0.0 || x + w > width as f64 + 2.0 || y + h > height as f64 + 2.0 {
                        push!("region_bounds", format!("region {} 超出画布边界", id));
                    }
                }
                // Two identical/overlapping click regions make selection ambiguous.
                for i in 0..regs.len() {
                    for j in (i + 1)..regs.len() {
                        let bbox = |r: &Value| -> (f64, f64, f64, f64) {
                            (
                                r.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("w").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0),
                            )
                        };
                        let (ax, ay, aw, ah) = bbox(&regs[i]);
                        let (bx, by, bw, bh) = bbox(&regs[j]);
                        let ix = (ax + aw).min(bx + bw) - ax.max(bx);
                        let iy = (ay + ah).min(by + bh) - ay.max(by);
                        if ix > 0.0 && iy > 0.0 {
                            let inter = ix * iy;
                            let union = (aw * ah) + (bw * bh) - inter;
                            // Only reject near-duplicate boxes (IoU > 0.82); nested annotations
                            // (e.g. phrase inside sentence) are allowed when distinct sizes.
                            if union > 0.0 && inter / union > 0.82 {
                                push!("region_overlap", format!("区域 {} 与 {} 几乎完全重叠，点击目标无法区分", regs[i].get("id").and_then(|x| x.as_str()).unwrap_or("?"), regs[j].get("id").and_then(|x| x.as_str()).unwrap_or("?")));
                            }
                        }
                    }
                }
                let ans = ak.get("regions").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                {
                    let mut seen_ans = std::collections::HashSet::new();
                    for a in &ans {
                        let s = a.as_str().unwrap_or("");
                        if !seen_ans.insert(s.to_string()) {
                            push!("answer_duplicate", format!("regions 答案重复了同一区域 {}；若多个对象各自分类/匹配，请改用 match（左项=多个对象，右项=分类/标签）", s));
                            break;
                        }
                    }
                }
                for a in &ans {
                    let aid = a.as_str().unwrap_or("");
                    if let Some(r) = regs.iter().find(|r| r.get("id").and_then(|x| x.as_str()) == Some(aid)) {
                        let lab = r.get("label").and_then(|x| x.as_str()).unwrap_or("").trim();
                        if lab.chars().count() >= 2 && task.contains(lab) {
                            push!("region_label_leak", format!("答案区域 {} 的标签「{}」直接出现在题面中，用户只看标签就能点对；请把区域标签改为中性编号/位置或让用户自行判断", aid, lab));
                            break;
                        }
                    }
                }
                if ans.is_empty() {
                    push!("answer_empty", "regions 答案键不能为空");
                }
                for a in &ans {
                    let s = a.as_str().unwrap_or("");
                    if !ids.iter().any(|x| x == s) {
                        push!("answer_region", format!("答案区域不存在：{}", s));
                    }
                }
                {
                    let labels: Vec<String> = ans
                        .iter()
                        .filter_map(|a| a.as_str())
                        .filter_map(|aid| regs.iter().find(|r| r.get("id").and_then(|x| x.as_str()) == Some(aid)))
                        .filter_map(|r| r.get("label").and_then(|x| x.as_str()).map(|s| s.trim().to_string()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    if labels.len() >= 2 {
                        let vis = visible_text(doc);
                        let vis_fold: String = vis.chars().filter(|c| !c.is_whitespace()).collect();
                        let seqs = [labels.join("、"), labels.join(","), labels.join("，"), labels.join(" "), labels.join("")];
                        if seqs.iter().any(|sq| {
                            let f: String = sq.chars().filter(|c| !c.is_whitespace()).collect();
                            f.chars().count() >= 2 && vis_fold.contains(&f)
                        }) {
                            push!("answer_leakage", "教学区直接按顺序列出了正确答案区域标签；请删除该列表，只保留中性编号/读图规则");
                        }
                    }
                }
                let multi = inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
                if !multi && ans.len() > 1 {
                    push!("answer_multi", "multi=false 但答案键有多个区域");
                }
                if regs.len() > 1 && ans.len() >= regs.len() && !ans.is_empty() {
                    push!("answer_trivial_all", "regions 把所有区域都设为正确答案，全选即对；请增加 1-2 个干扰区域，或减少答案/改用 order/match/text");
                }
                let req = inter.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
                if req > 0 && ans.len() as u64 != req {
                    push!("answer_count", format!("requiredCount={} 但答案键有 {} 个区域", req, ans.len()));
                }
            }
        }
        "choice" => {
            let options: Vec<String> = inter
                .get("options")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
                .unwrap_or_default();
            if options.len() < 2 {
                push!("choice_options", "choice 至少需要 2 个选项");
            }
            if options.len() > 12 {
                push!("choice_options", "choice 选项不超过 12 个");
            }
            let mut seen = std::collections::HashSet::new();
            for o in &options {
                if o.is_empty() || !seen.insert(o.clone()) {
                    push!("choice_duplicate", "choice 选项不能为空或重复");
                }
            }
            let multi = inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
            if multi {
                let ans: Vec<String> = ak
                    .get("choices")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                if ans.is_empty() {
                    push!("answer_empty", "多选答案键不能为空");
                }
                for a in &ans {
                    if !options.iter().any(|o| o == a) {
                        push!("answer_choice", format!("答案选项不在 options 中：{}", a));
                    }
                }
            } else {
                let ans = ak.get("choice").and_then(|x| x.as_str()).unwrap_or("").trim();
                if ans.is_empty() {
                    push!("answer_empty", "choice 答案键不能为空");
                } else if !options.iter().any(|o| o == ans) {
                    push!("answer_choice", format!("答案选项不在 options 中：{}", ans));
                }
            }
        }
        "table" => {
            let headers = inter.get("headers").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let rows = inter.get("rows").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if headers.is_empty() || rows.is_empty() {
                push!("table_shape", "table 交互需要至少 1 列表头和 1 行输入格");
            }
            let cells = ak.get("cells").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if cells.is_empty() {
                push!("answer_empty", "table 答案键 cells 不能为空");
            }
            let ncols = headers.len().max(rows.iter().filter_map(|r| r.as_array().map(|a| a.len())).max().unwrap_or(0));
            let mut seen = std::collections::HashSet::new();
            for c in &cells {
                let r = c.get("r").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                let cc = c.get("c").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                let val = c.get("value").and_then(|v| v.as_str()).unwrap_or("").trim();
                if r as usize >= rows.len() || cc as usize >= ncols {
                    push!("answer_bounds", format!("table 答案格 ({},{}) 超出表格范围", r, cc));
                    break;
                }
                if val.is_empty() {
                    push!("answer_empty", "table 答案格 value 不能为空");
                    break;
                }
                if !seen.insert((r, cc)) {
                    push!("answer_duplicate", format!("table 答案格 ({},{}) 重复", r, cc));
                    break;
                }
                // If the visible content already shows the exact expected fill-in values, it is answer leakage.
                let vis_early = visible_text(doc);
                let unique_vals: Vec<&str> = cells.iter().filter_map(|x| x.get("value").and_then(|v| v.as_str()).map(|s| s.trim())).filter(|s| s.chars().count() >= 3).collect();
                if !unique_vals.is_empty() && unique_vals.iter().all(|v| vis_early.contains(*v)) {
                    push!("answer_leakage", "教学区表格已填入与答案键相同的全部待填值，题目退化为照抄");
                    break;
                }
            }
        }
        "match" => {
            let lefts: Vec<String> = inter.get("left").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
            let rights: Vec<String> = inter.get("right").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
            if lefts.len() < 2 || rights.len() < 2 {
                push!("match_lists", "match 交互至少需要 2 个左项和 2 个右项");
            }
            if lefts.len() > 12 || rights.len() > 12 {
                push!("match_lists", "match 左右项各不超过 12 个");
            }
            let mut uniq_l = std::collections::HashSet::new();
            for x in &lefts {
                if !uniq_l.insert(x.clone()) { push!("match_duplicate", "match 左项不能重复"); break; }
            }
            let mut uniq_r = std::collections::HashSet::new();
            for x in &rights {
                if !uniq_r.insert(x.clone()) { push!("match_duplicate", "match 右项不能重复"); break; }
            }
            let pairs = ak.get("pairs").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if pairs.is_empty() {
                push!("answer_empty", "match 答案键 pairs 不能为空");
            }
            let allow_reuse = inter.get("allowReuse").and_then(|x| x.as_bool()).unwrap_or(true);
            let mut seen_l = std::collections::HashSet::new();
            let mut seen_r = std::collections::HashSet::new();
            for p in &pairs {
                let l = p.get("left").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                let r = p.get("right").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                if !lefts.contains(&l) {
                    push!("answer_match", format!("match 左项不在 left 中：{}", l));
                    break;
                }
                if !rights.contains(&r) {
                    push!("answer_match", format!("match 右项不在 right 中：{}", r));
                    break;
                }
                if !seen_l.insert(l) {
                    push!("answer_duplicate", "match 同一个左项出现多个答案");
                    break;
                }
                if !allow_reuse && !seen_r.insert(r) {
                    push!("answer_duplicate", "match 不允许复用右项但答案重复使用了右项");
                    break;
                }
            }
                      // table-row leakage for match
            if !pairs.is_empty() {
                let mut table_hit = false;
                if let Some(cs) = doc.get("content").and_then(|x| x.as_array()) {
                    for c in cs {
                        if c.get("type").and_then(|x| x.as_str()) == Some("table") {
                            let rowtxt = serde_json::to_string(c).unwrap_or_default().to_ascii_lowercase();
                            if pairs.iter().all(|p| {
                                let l = p.get("left").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                                let r = p.get("right").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                                !l.is_empty() && !r.is_empty() && rowtxt.contains(&l) && rowtxt.contains(&r)
                            }) {
                                table_hit = true;
                                break;
                            }
                        }
                    }
                }
                if table_hit {
                    push!("answer_leakage", "match 教学区表格已按正确配对列出左右项答案；请删除该对照表，只给规则/不同示例");
                }
            }
        }
        "order" => {
            let items: Vec<String> = inter
                .get("items")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
                .unwrap_or_default();
            if items.len() < 2 {
                push!("order_items", "order 至少需要 2 个可排序条目");
            }
            if items.len() > 30 {
                push!("order_items", "order 条目不超过 30 个");
            }
            if items.len() >= 2 && items.iter().all(|it| {
                let n = it.chars().count();
                n <= 3 && it.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            }) {
                push!("order_items_opaque", "order.items 只是编号/字母，不是可读的真实条目文本；请写成条目内容（如镜头/朝代/步骤描述）");
            }
            let mut seen = std::collections::HashSet::new();
            for it in &items {
                if it.is_empty() || !seen.insert(it.clone()) {
                    push!("order_duplicate", "order 条目不能为空或重复");
                }
            }
            let ans: Vec<String> = ak
                .get("order")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
                .unwrap_or_default();
            if ans.is_empty() {
                push!("answer_empty", "order 答案键不能为空");
            } else {
                let mut seen_ans = std::collections::HashSet::new();
                for a in &ans {
                    if !items.contains(a) {
                        push!("answer_order", format!("order 答案条目不在 items 中：{}", a));
                        break;
                    }
                    if !seen_ans.insert(a.clone()) {
                        push!("answer_order", "order 答案条目不能重复");
                        break;
                    }
                }
                let req = inter.get("requiredCount").and_then(|x| x.as_u64()).unwrap_or(0);
                if req > 0 && ans.len() as u64 != req {
                    push!("answer_count", format!("order requiredCount={} 但答案有 {} 项", req, ans.len()));
                }
                let task_now = doc_task(doc);
                let wants_all = task_now.contains("全部") || task_now.contains("所有") || task_now.contains("完整") || task_now.contains("排出全部");
                if wants_all && ans.len() != items.len() {
                    push!("answer_order", "题面要求排列全部条目，但答案不是 items 的完整排列");
                } else if req == 0 && ans.len() != items.len() && !(task_now.contains("选") || task_now.contains("挑") || task_now.contains("前") || task_now.contains("优先")) {
                    // Allow ordered subsets only when task explicitly asks selecting a subset; otherwise a partial order is suspicious.
                    push!("answer_order", "order 答案应为 items 的完整排列；若是选部分条目排序，请在 task 写清并在 interaction 设置 requiredCount");
                }
            }
        }
        "speak" => {
            let material = inter.get("material").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if material.iter().all(|x| x.as_str().map(|s| s.trim().is_empty()).unwrap_or(true)) {
                push!("speak_material", "speak 交互需要 material（要朗读/口述的内容）");
            }
            let has_rubric = ak.get("rubric").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false)
                || ak.get("key_points").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
            if !has_rubric {
                push!("answer_rubric", "speak 需要 rubric/key_points 供判分");
            }
        }
        "text" | "code" | "canvas" => {
            let has_rubric = ak
                .get("rubric")
                .and_then(|x| x.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false)
                || ak
                    .get("key_points")
                    .and_then(|x| x.as_array())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
                || ak
                    .get("reference_answer")
                    .and_then(|x| x.as_str())
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
            if !has_rubric {
                push!("answer_rubric", format!("{} 需要 rubric/key_points/reference_answer 供判分", itype));
            }
            if itype == "canvas" {
                let sc = doc.get("scene").cloned().unwrap_or(Value::Null);
                if sc.get("kind").and_then(|x| x.as_str()) != Some("canvas") {
                    push!("canvas_scene", "canvas 交互缺少 canvas scene");
                } else {
                    let width = sc.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
                    let height = sc.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                    if !(100..=1400).contains(&width) || !(80..=1000).contains(&height) {
                        push!("canvas_size", "canvas 尺寸必须在 100..1400 x 80..1000");
                    }
                    let bg = sc.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
                    if !bg.trim().is_empty() && !svg_viewbox_ok(bg) {
                        push!("canvas_background", "canvas backgroundSvg 缺少有效 viewBox");
                    }
                }
            }
        }
        other => push!("interaction_type", format!("interaction 类型不合法：{}", other)),
    }

    // All-options/all-regions-as-answer is trivial (selecting everything always passes).
    if itype == "choice" {
        if let Some(options) = inter.get("options").and_then(|x| x.as_array()) {
            let ans_n = ak.get("choices").and_then(|x| x.as_array()).map(|a| a.len())
                .unwrap_or_else(|| usize::from(ak.get("choice").and_then(|x| x.as_str()).map(|s| !s.trim().is_empty()).unwrap_or(false)));
            if options.len() > 1 && ans_n >= options.len() {
                push!("answer_trivial_all", "选择题把所有选项都设为正确答案，无法区分对错");
            }
        }
    }

    // Recall/list tasks must not ship the complete answer table as teaching content.
    if !legacy_flag && matches!(itype, "text" | "code" | "canvas" | "speak" | "order" | "table") {
        let recall = ["默写", "写出", "列出", "按顺序写出", "按顺序列出"].iter().any(|k| task.contains(k))
            && !["根据下表", "根据表格", "观察下表", "读表", "阅读表格", "如下表", "见下表"].iter().any(|k| task.contains(k));
        if recall {
            let mut table_rows = 0usize;
            for c in &content {
                if c.get("type").and_then(|x| x.as_str()) == Some("table") {
                    table_rows += c.get("rows").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                }
            }
            if table_rows >= 3 {
                push!("answer_leakage", "题面要求默写/写出/列出，但教学区表格已给出成组答案；请删除该表格，只留最小概念/示例（不同项）");
            }
        }
    }

    // Generalized leakage check across all answer types (content + placeholders).
    let mut vis = visible_text(doc);
    if let Some(p) = inter.get("placeholder").and_then(|x| x.as_str()) {
        vis.push('\n');
        vis.push_str(p);
    }
    if let Some(p) = inter.get("starter").and_then(|x| x.as_str()) {
        vis.push('\n');
        vis.push_str(p);
    }
    if !legacy_flag {
        if text_leaks_answers(&vis, doc) {
            push!("answer_leakage", "教学板书/题干/占位提示中出现了答案、选项或解题结论（答案泄漏）");
        }
    }
    issues
}

// ---------------------------------------------------------------- deterministic render check

pub fn render_check(doc: &Value) -> RenderCheck {
    let mut issues: Vec<String> = Vec::new();
    let content = doc.get("content").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut comp_types: Vec<String> = Vec::new();
    let mut svg_count = 0usize;
    let mut path_count = 0usize;
    let mut fixed_paths = 0usize;
    let mut text_len = 0usize;
    for c in &content {
        let typ = c.get("type").and_then(|x| x.as_str()).unwrap_or("").to_string();
        comp_types.push(typ.clone());
        match typ.as_str() {
            "svg" => {
                let svg = c.get("svg").and_then(|x| x.as_str()).unwrap_or("");
                svg_count += 1;
                if !svg_viewbox_ok(svg) {
                    issues.push("svg 缺少有效 viewBox，无法稳定渲染".into());
                }
                let low = svg.to_ascii_lowercase();
                let mut idx = 0usize;
                while let Some(rel) = low[idx..].find("<path") {
                    let a = idx + rel;
                    let Some(gt) = svg[a..].find('>') else { break };
                    let tag = &svg[a..a + gt];
                    path_count += 1;
                    if tag.to_ascii_lowercase().contains("fill=\"none\"") {
                        fixed_paths += 1;
                    }
                    idx = a + gt + 1;
                }
            }
            "markdown" => text_len += c.get("text").and_then(|x| x.as_str()).unwrap_or("").chars().count(),
            "callout" => text_len += c.get("text").and_then(|x| x.as_str()).unwrap_or("").chars().count(),
            "board" | "regions" | "canvas" => {
                if c.get("scene").is_none() {
                    issues.push(format!("{} 组件缺少 scene，无法渲染", typ));
                }
            }
            "html" => {}
            _ => {}
        }
    }
    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut board_summary = Value::Null;
    let mut targets = 0u64;
    if itype == "board" {
        let sc = doc.get("scene").cloned().unwrap_or_else(|| json!({}));
        let w = sc.get("w").and_then(|x| x.as_u64()).unwrap_or(0);
        let h = sc.get("h").and_then(|x| x.as_u64()).unwrap_or(0);
        targets = w.saturating_mul(h);
        if targets == 0 {
            issues.push("棋盘可点击目标数为 0（宽高非法）".into());
        }
        let types = sc.get("pieceTypes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let pieces = sc.get("pieces").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let mut by_type = serde_json::Map::new();
        let mut by_color = serde_json::Map::new();
        for p in &pieces {
            let typ = p.get("type").and_then(|x| x.as_str()).unwrap_or("?").to_string();
            let entry = by_type.entry(typ.clone()).or_insert_with(|| json!(0));
            if let Some(n) = entry.as_u64() {
                *entry = json!(n + 1);
            }
            let color = types
                .iter()
                .find(|t| t.get("id").and_then(|x| x.as_str()) == Some(typ.as_str()))
                .and_then(|t| t.get("color").and_then(|x| x.as_str()))
                .unwrap_or("#8A94A0")
                .to_string();
            let ce = by_color.entry(color).or_insert_with(|| json!(0));
            if let Some(n) = ce.as_u64() {
                *ce = json!(n + 1);
            }
        }
        for t in &types {
            let id = t.get("id").and_then(|x| x.as_str()).unwrap_or("");
            let color = t.get("color").and_then(|x| x.as_str()).unwrap_or("");
            if id.is_empty() || !is_valid_color(color) {
                issues.push(format!("pieceType {} 无法着色渲染", id));
            }
        }
        if !pieces.is_empty() && types.is_empty() {
            issues.push("棋盘有棋子但未声明 pieceTypes，无法渲染棋子颜色/形状".into());
        }
        if pieces.len() > (w * h) as usize {
            issues.push("棋子数量超过棋盘可容纳格子数".into());
        }
        board_summary = json!({
            "w": w, "h": h, "pieces": pieces.len(), "byType": by_type, "byColor": by_color,
            "pieceTypes": types.iter().filter_map(|t| t.get("id").and_then(|x| x.as_str())).collect::<Vec<_>>(),
            "marks": sc.get("marks").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            "targets": targets
        });
    } else if itype == "regions" {
        let sc = doc.get("scene").cloned().unwrap_or_else(|| json!({}));
        let regs = sc.get("regions").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        targets = regs.len() as u64;
        if targets == 0 {
            issues.push("regions 可点击目标数为 0".into());
        }
        let bg = sc.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
        if !svg_viewbox_ok(bg) {
            issues.push("regions 背景 SVG 无效，无法渲染".into());
        }
    } else if itype == "canvas" {
        let sc = doc.get("scene").cloned().unwrap_or_else(|| json!({}));
        let w = sc.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
        let h = sc.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
        if w < 100 || h < 80 {
            issues.push("画布尺寸无效，无法渲染".into());
        }
        let bg = sc.get("backgroundSvg").and_then(|x| x.as_str()).unwrap_or("");
        if !bg.trim().is_empty() && !svg_viewbox_ok(bg) {
            issues.push("画布背景 SVG 无效".into());
        }
    } else if itype == "choice" {
        targets = inter.get("options").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        if targets < 2 {
            issues.push("选择题可点击选项少于 2".into());
        }
    } else if itype == "table" {
        let rows = inter.get("rows").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        let cols = inter.get("headers").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        targets = rows.saturating_mul(cols.max(1));
        if targets == 0 {
            issues.push("table 交互没有可输入单元格".into());
        }
    } else if itype == "match" {
        let lefts = inter.get("left").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        let rights = inter.get("right").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        targets = lefts;
        if lefts < 2 || rights < 2 {
            issues.push("match 左右项不足 2 个".into());
        }
    } else if itype == "order" {
        targets = inter.get("items").and_then(|x| x.as_array()).map(|a| a.len() as u64).unwrap_or(0);
        if targets < 2 {
            issues.push("排序题可点击条目少于 2".into());
        }
    } else if itype == "speak" {
        targets = 1;
        let material = inter.get("material").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
        if !material {
            issues.push("朗读/口述材料为空".into());
        }
    } else if itype == "text" || itype == "code" {
        targets = 1;
    } else {
        issues.push(format!("未知交互类型：{}", itype));
    }
    if content.is_empty() {
        issues.push("教学区没有可渲染组件".into());
    }
    RenderCheck {
        ok: issues.is_empty(),
        issues,
        summary: json!({
            "components": comp_types,
            "svgCount": svg_count,
            "pathCount": path_count,
            "pathsWithFill": fixed_paths,
            "textLen": text_len,
            "interaction": itype,
            "targets": targets,
            "board": board_summary
        }),
    }
}

// ---------------------------------------------------------------- summary + fallback

pub fn doc_summary(doc: &Value) -> String {
    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));
    match itype {
        "board" => {
            let sc = doc.get("scene").cloned().unwrap_or_else(|| json!({}));
            let w = sc.get("w").and_then(|x| x.as_u64()).unwrap_or(9);
            let h = sc.get("h").and_then(|x| x.as_u64()).unwrap_or(w);
            let mut by_side: Vec<(String, usize)> = Vec::new();
            for p in sc.get("pieces").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                let side = p
                    .get("side")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| p.get("type").and_then(|x| x.as_str()))
                    .unwrap_or("?")
                    .to_string();
                if let Some(e) = by_side.iter_mut().find(|(s, _)| *s == side) {
                    e.1 += 1;
                } else {
                    by_side.push((side, 1));
                }
            }
            let pieces = if by_side.is_empty() {
                "无预置子".to_string()
            } else {
                by_side
                    .iter()
                    .map(|(s, n)| format!("{}{}", s, n))
                    .collect::<Vec<_>>()
                    .join("/")
            };
            let mut coords: Vec<String> = Vec::new();
            if let Some(a) = ak.get("points").and_then(|x| x.as_array()) {
                for p in a {
                    if let (Some(x), Some(y)) = (
                        p.get("x").and_then(|v| v.as_u64()),
                        p.get("y").and_then(|v| v.as_u64()),
                    ) {
                        let mut label = coord_label(x, y);
                        if let Some(s) = p.get("side").and_then(|v| v.as_str()) {
                            label = format!("{}({})", label, s);
                        }
                        if !coords.contains(&label) {
                            coords.push(label);
                        }
                    }
                }
            }
            if let Some(ms) = ak.get("moves").and_then(|x| x.as_array()) {
                for m in ms {
                    let f = m.get("from");
                    let t = m.get("to");
                    let fmt = |p: Option<&Value>| -> String {
                        let x = p.and_then(|v| v.get("x")).and_then(|v| v.as_u64()).unwrap_or(0);
                        let y = p.and_then(|v| v.get("y")).and_then(|v| v.as_u64()).unwrap_or(0);
                        coord_label(x, y)
                    };
                    coords.push(format!("{}→{}", fmt(f), fmt(t)));
                }
            }
            let mode = inter.get("mode").and_then(|x| x.as_str()).unwrap_or("mark");
            format!(
                "board {}x{}；{}；{}；答案 {}；{}",
                w,
                h,
                pieces,
                mode,
                if coords.is_empty() { "（无）".to_string() } else { coords.join(" ") },
                if inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false) { "多选" } else { "单选" }
            )
        }
        "choice" => {
            let opts = inter
                .get("options")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" / "))
                .unwrap_or_default();
            let ans = if let Some(c) = ak.get("choice").and_then(|x| x.as_str()) {
                c.to_string()
            } else if let Some(a) = ak.get("choices").and_then(|x| x.as_array()) {
                a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("、")
            } else {
                String::new()
            };
            format!("choice；选项：{}；答案：{}", opts, if ans.is_empty() { "（无）".to_string() } else { ans })
        }
        "regions" => {
            let regs = ak
                .get("regions")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            format!("regions；答案 {}", if regs.is_empty() { "（无）".into() } else { regs })
        }
        "match" => {
            let l = inter.get("left").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let r = inter.get("right").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let ans = ak.get("pairs").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            format!("match；左 {} 项 / 右 {} 项；答案 {} 对", l, r, ans)
        }
        "table" => {
            let rows = inter.get("rows").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let cols = inter.get("headers").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let ans = ak.get("cells").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            format!("table {}行×{}列；答案 {} 格", rows, cols, ans)
        }
        "order" => {
            let items = inter.get("items").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            let ans = ak
                .get("order")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("→"))
                .unwrap_or_default();
            format!("order {} 项；答案 {}", items, if ans.is_empty() { "（无）".into() } else { ans })
        }
        "speak" => format!(
            "speak；{} 行材料；开放口述",
            inter.get("material").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0)
        ),
        "code" => format!(
            "code({})；开放作答",
            inter.get("language").and_then(|x| x.as_str()).unwrap_or("text")
        ),
        "canvas" => "canvas；自由绘制".to_string(),
        _ => "text；开放作答".to_string(),
    }
}

/// Safe degraded fallback: generic concept card + text control, never an unrelated board.
pub fn fallback_doc(goal: &str, item: &str, variant: Option<&str>) -> Value {
    let task = variant
        .map(|v| v.to_string())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| item.to_string());
    let g = short(goal, 60);
    let it = short(item, 80);
    let content = json!([
        {
            "type": "callout",
            "tone": "warn",
            "title": "通用练习卡（安全降级）",
            "text": "本轮未能生成通过校验的专属画板，已改用不含领域假设的通用练习卡；你可以直接作答，或点「下一题」重试。"
        },
        {
            "type": "callout",
            "tone": "info",
            "title": "本轮目标",
            "text": if g.is_empty() { it.clone() } else { format!("方向目标：{}；当前练习：{}", g, it) }
        },
        {
            "type": "markdown",
            "text": "按题目要求写清你的思路：先复述要解决的问题，再给出关键步骤或结论，最后用一句话说明如何自查。"
        }
    ]);
    normalize_doc(&json!({
        "schema_version": SCHEMA_VERSION,
        "task": task,
        "content": content,
        "interaction": {"type": "text", "placeholder": "写出你的作答与依据", "multiline": true},
        "answer_key": {
            "key_points": ["切题作答", "给出关键步骤或结论", "说明自查依据"],
            "reference_answer": "",
            "rubric": ["是否切题", "是否有具体步骤或结论", "是否给出可检查的依据"]
        },
        "verifier": "rubric-v1",
        "degraded": true
    }))
}

/// Check whether control carries an ArtboardDoc (new wire format or legacy with doc embedded).
pub fn doc_from_control(control: &Value) -> Option<Value> {
    if control.get("schema_version").and_then(|x| x.as_str()) == Some(SCHEMA_VERSION)
        && control.get("interaction").is_some()
    {
        return Some(normalize_doc(control));
    }
    if let Some(d) = control.get("artboard_doc") {
        if d.is_object() {
            return Some(normalize_doc(d));
        }
    }
    None
}

/// Build a general answer-key explanation for rubric hints/reviews (text/code/canvas/regions).
pub fn reference_summary(doc: &Value) -> Option<String> {
    let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
    let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));
    match itype {
        "match" => {
            let pairs = ak.get("pairs").and_then(|x| x.as_array()).map(|a| {
                a.iter().filter_map(|p| {
                    let l = p.get("left")?.as_str()?;
                    let r = p.get("right")?.as_str()?;
                    Some(format!("{}→{}", short(l, 18), short(r, 18)))
                }).collect::<Vec<_>>().join("；")
            }).unwrap_or_default();
            if pairs.is_empty() { None } else { Some(format!("参考配对：{}", pairs)) }
        }
        "table" => {
            let vals = ak.get("cells").and_then(|x| x.as_array()).map(|a| {
                a.iter().filter_map(|c| {
                    let r = c.get("r")?.as_u64()? + 1;
                    let col = c.get("c")?.as_u64()?;
                    let v = c.get("value")?.as_str()?;
                    Some(format!("{}{}={}", (b'A' + col as u8) as char, r, short(v, 24)))
                }).collect::<Vec<_>>().join("；")
            }).unwrap_or_default();
            if vals.is_empty() { None } else { Some(format!("参考答案格：{}", vals)) }
        }
        "order" => {
            let ans = ak.get("order").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" → ")).unwrap_or_default();
            if ans.is_empty() { None } else { Some(format!("正确顺序：{}", ans)) }
        }
        "board" | "regions" | "choice" => {
            let s = doc_summary(doc);
            let ans = s.split("答案").nth(1).map(|x| x.trim().trim_end_matches('；').to_string()).unwrap_or_default();
            if ans.is_empty() || ans == "（无）" {
                None
            } else if itype == "choice" {
                Some(format!("正确选项：{}", ans))
            } else if itype == "regions" {
                Some(format!("参考区域：{}", ans))
            } else {
                Some(format!("参考坐标：{}", ans.split('；').next().unwrap_or(&ans)))
            }
        }
        _ => {
            let ref_ans = ak.get("reference_answer").and_then(|x| x.as_str()).unwrap_or("").trim();
            if !ref_ans.is_empty() {
                return Some(format!("参考答案：{}", short(ref_ans, 120)));
            }
            let pts = ak
                .get("key_points")
                .or_else(|| ak.get("rubric"))
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .map(|s| short(s, 40))
                        .collect::<Vec<_>>()
                        .join("；")
                })
                .unwrap_or_default();
            if pts.is_empty() {
                None
            } else {
                Some(format!("判定要点：{}", pts))
            }
        }
    }
}

#[cfg(test)]
mod phaseb_tests {
    use super::*;

    #[test]
    fn order_speak_table_normalize_validate_and_rendercheck() {
        let order = normalize_doc(&json!({
            "task": "按时间顺序排列",
            "content": [{"type": "markdown", "text": "先秦后汉。"}],
            "interaction": {"type": "order", "items": ["汉", "秦", "唐"]},
            "answer_key": {"order": ["秦", "汉", "唐"]}
        }));
        assert_eq!(order["interaction"]["type"], "order");
        assert!(validate_doc(&order).is_empty(), "{:?}", validate_doc(&order));
        assert!(render_check(&order).ok);
        let mut bad = order.clone();
        bad["answer_key"]["order"] = json!(["秦", "唐"]);
        assert!(validate_doc(&bad).iter().any(|i| i.code == "answer_order"));

        let speak = normalize_doc(&json!({
            "task": "朗读元音",
            "content": [{"type": "table", "headers": ["音"], "rows": [["/i:/"]]}],
            "scene": {"kind": "regions", "width": 200, "height": 100, "regions": [{"id":"a","x":0,"y":0,"w":10,"h":10}]},
            "interaction": {"type": "speak", "prompt": "依次读", "material": ["/i:/ /a:/"], "checklist": ["读完整"]},
            "answer_key": {"rubric": ["发音清楚"]}
        }));
        assert_eq!(speak["interaction"]["type"], "speak");
        assert!(speak.get("scene").is_none(), "stale scene should be stripped for non-spatial interactions");
        assert!(validate_doc(&speak).is_empty(), "{:?}", validate_doc(&speak));

        let table = normalize_doc(&json!({
            "task": "填写员工表格",
            "content": [{"type": "markdown", "text": "请填写姓名与部门。"}],
            "interaction": {"type": "table", "headers": ["姓名", "部门"], "rows": [["", ""]], "prompt": "填写表格"},
            "answer_key": {"cells": {"A1": "张明", "B1": "研发部"}}
        }));
        assert_eq!(table["interaction"]["type"], "table");
        assert_eq!(table["answer_key"]["cells"].as_array().unwrap().len(), 2);
        assert!(validate_doc(&table).is_empty(), "{:?}", validate_doc(&table));
        assert!(render_check(&table).ok);
        let leaky = normalize_doc(&json!({
            "task": "填写员工表格",
            "content": [{"type": "table", "headers": ["姓名", "部门"], "rows": [["张明", "研发部"]]}],
            "interaction": {"type": "table", "headers": ["姓名", "部门"], "rows": [["", ""]]},
            "answer_key": {"cells": [{"r": 0, "c": 0, "value": "张明"}, {"r": 0, "c": 1, "value": "研发部"}]}
        }));
        assert!(validate_doc(&leaky).iter().any(|i| i.code == "answer_leakage"), "{:?}", validate_doc(&leaky));
    }

    #[test]
    fn nested_regions_allowed_identical_rejected_and_mark_allow_occupied() {
        let base = json!({
            "task": "在图中点出区域",
            "content": [],
            "scene": {
                "kind": "regions", "width": 300, "height": 200,
                "backgroundSvg": "<svg viewBox='0 0 300 200'><rect width='300' height='200' fill='#EEE'/><circle cx='80' cy='60' r='20' fill='#9CC6D2'/><rect x='150' y='110' width='80' height='40' fill='#E8A15D'/></svg>",
                "regions": [
                    {"id":"big","label":"A","x":10,"y":10,"w":200,"h":100},
                    {"id":"small","label":"B","x":40,"y":20,"w":80,"h":40}
                ]
            },
            "interaction": {"type": "regions", "multi": false},
            "answer_key": {"regions": ["small"]}
        });
        let nested = normalize_doc(&base);
        assert!(validate_doc(&nested).is_empty(), "{:?}", validate_doc(&nested));
        let mut dup = base.clone();
        dup["scene"]["regions"][1] = json!({"id":"small","label":"B","x":10,"y":10,"w":200,"h":100});
        let dupd = normalize_doc(&dup);
        assert!(validate_doc(&dupd).iter().any(|i| i.code == "region_overlap"), "{:?}", validate_doc(&dupd));

        let mark = normalize_doc(&json!({
            "task": "标出两枚已有棋子",
            "scene": {
                "kind": "board", "w": 5, "h": 5,
                "pieceTypes": [{"id":"black","side":"black","color":"#1B2026"}],
                "pieces": [{"x":1,"y":1,"type":"black","side":"black"}]
            },
            "content": [], "interaction": {"type": "board", "mode": "mark", "occupiedPolicy": "allow", "multi": false},
            "answer_key": {"points": [[1,1]]}
        }));
        assert!(validate_doc(&mark).is_empty(), "{:?}", validate_doc(&mark));
    }

    #[test]
    fn phasec_structured_svg_auto_redact_and_order_table_mapping() {
        // Structured svg object (viewBox + shapes) is converted to sanitized SVG markup.
        let doc = normalize_doc(&json!({
            "task": "说出两层的名称",
            "content": [
                {"type": "markdown", "text": "根据下图回答。"},
                {"type": "svg", "viewBox": "0 0 200 100", "shapes": [
                    {"type": "rect", "x": 10, "y": 10, "width": 80, "height": 40, "fill": "#9CC6D2"},
                    {"type": "text", "x": 50, "y": 35, "text": "下层", "fontSize": 12}
                ]}
            ],
            "interaction": {"type": "text", "placeholder": "写出答案 7"},
            "answer_key": {"key_points": ["7"], "reference_answer": "答案是 7", "rubric": ["写 7"]}
        }));
        assert!(doc["content"][1]["svg"].as_str().unwrap().contains("<rect"));
        // placeholder containing digits/answer is cleared by auto_redact_leak; answer-bearing content is redacted.
        let doc = auto_redact_leak(&doc).unwrap_or(doc);
        assert_eq!(doc["interaction"]["placeholder"], "");

        // Order items that are opaque letters map through a content table.
        let order = normalize_doc(&json!({
            "task": "按时间顺序排列",
            "content": [{"type": "table", "headers": ["代号", "朝代"], "rows": [["A", "秦"], ["B", "汉"], ["C", "唐"]]}],
            "interaction": {"type": "order", "items": ["C", "A", "B"]},
            "answer_key": {"order": ["A", "B", "C"]}
        }));
        let items = order["interaction"]["items"].as_array().unwrap();
        assert_eq!(items[0].as_str(), Some("唐"));
        assert_eq!(order["answer_key"]["order"][0].as_str(), Some("秦"));
        assert!(validate_doc(&order).is_empty(), "{:?}", validate_doc(&order));

        // Regions whose answer labels are listed verbatim in content are auto-redacted.
        let rg = normalize_doc(&json!({
            "task": "圈出元音字母",
            "content": [{"type": "callout", "tone": "info", "text": "五个元音是 A、E、I、O、U。"}],
            "scene": {"kind": "regions", "width": 300, "height": 120,
                "backgroundSvg": "<svg viewBox='0 0 300 120'><rect width='300' height='120' fill='#fff'/><text x='30' y='80'>A B C D E</text><circle cx='100' cy='60' r='20' fill='#9CC6D2'/></svg>",
                "regions": [
                    {"id":"a","label":"A","x":10,"y":40,"w":30,"h":30},
                    {"id":"e","label":"E","x":80,"y":40,"w":30,"h":30},
                    {"id":"c","label":"区域3","x":180,"y":40,"w":30,"h":30}
                ]},
            "interaction": {"type": "regions", "multi": true},
            "answer_key": {"regions": ["a","e"]}
        }));
        let rg = auto_redact_leak(&rg).unwrap_or(rg);
        assert!(validate_doc(&rg).is_empty(), "{:?}", validate_doc(&rg));
    }

    #[test]
    fn phasec_match_and_lints() {
        let m = normalize_doc(&json!({
            "task": "把协议与层配对",
            "content": [{"type": "markdown", "text": "回忆分层模型。"}],
            "interaction": {"type": "match", "left": ["HTTP", "IP"], "right": ["应用层", "网络层"]},
            "answer_key": {"pairs": [{"left":"HTTP","right":"应用层"},{"left":"IP","right":"网络层"}]}
        }));
        assert_eq!(m["interaction"]["type"], "match");
        assert!(validate_doc(&m).is_empty(), "{:?}", validate_doc(&m));

        // speak with a written task is rejected.
        let speak = normalize_doc(&json!({
            "task": "写出重音位置",
            "content": [{"type": "markdown", "text": "听读材料。"}],
            "interaction": {"type": "speak", "material": ["hello"], "checklist": ["读完整"]},
            "answer_key": {"rubric": ["读对"]}
        }));
        assert!(validate_doc(&speak).iter().any(|i| i.code == "speak_task_mismatch"), "{:?}", validate_doc(&speak));

        // board marking every intersection is trivial.
        let all = normalize_doc(&json!({
            "task": "点出所有交叉点",
            "content": [],
            "scene": {"kind": "board", "w": 3, "h": 3, "pieceTypes": [{"id":"b","side":"b","color":"#1B2026"}], "pieces": []},
            "interaction": {"type": "board", "mode": "mark", "multi": true},
            "answer_key": {"points": [[0,0],[1,0],[2,0],[0,1],[1,1],[2,1],[0,2],[1,2],[2,2]]}
        }));
        assert!(validate_doc(&all).iter().any(|i| i.code == "answer_trivial_all"));
    }

    #[test]
    fn task_count_check_only_trusts_explicit_total() {
        assert_eq!(task_claimed_count("请标出共五处位置"), Some(5));
        assert_eq!(task_claimed_count("共 12 个点"), Some(12));
        assert_eq!(task_claimed_count("指出六条边的格数与中心点"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board_doc() -> Value {
        normalize_doc(&json!({
            "schema_version": "artboard-1",
            "task": "在棋盘上标出白棋这一块的两口气",
            "scene": {
                "kind": "board", "w": 9, "h": 9, "theme": "wood",
                "pieceTypes": [
                    {"id": "black", "label": "黑", "side": "black", "shape": "circle", "color": "black"},
                    {"id": "white", "label": "白", "side": "white", "shape": "circle", "color": "white"}
                ],
                "pieces": [
                    {"x": 2, "y": 2, "type": "white", "side": "white"},
                    {"x": 3, "y": 2, "type": "white", "side": "white"},
                    {"x": 2, "y": 3, "type": "black", "side": "black"},
                    {"x": 3, "y": 3, "type": "black", "side": "black"}
                ]
            },
            "content": [{"type": "markdown", "text": "白子相连成块，数它四周的空点。"}],
            "interaction": {"type": "board", "mode": "mark", "multi": true},
            "answer_key": {"points": [[1, 2], [2, 1]]}
        }))
    }

    #[test]
    fn normalize_board_keeps_side_colors_and_shares_scene() {
        let d = board_doc();
        assert_eq!(d["schema_version"], SCHEMA_VERSION);
        assert_eq!(d["scene"]["pieceTypes"][0]["color"], "#1B2026");
        assert_eq!(d["scene"]["pieceTypes"][1]["color"], "#F5F7F8");
        // reference board injected from same scene
        let comps = d["content"].as_array().unwrap();
        assert!(comps.iter().any(|c| c["type"] == "board" && c["scene"] == d["scene"]));
        assert!(validate_doc(&d).is_empty(), "{:?}", validate_doc(&d));
        assert!(render_check(&d).ok);
    }

    #[test]
    fn validate_rejects_bad_answer_invariants_and_leaks() {
        let mut d = board_doc();
        d["answer_key"]["points"] = json!([{"x": 2, "y": 2}]);
        let issues = validate_doc(&d);
        assert!(issues.iter().any(|i| i.code == "answer_occupied"), "{:?}", issues);

        let mut d = board_doc();
        d["answer_key"]["points"] = json!([{"x": 3, "y": 5}]);
        d["interaction"]["requiredCount"] = json!(1);
        d["interaction"]["multi"] = json!(false);
        assert!(validate_doc(&d).is_empty(), "{:?}", validate_doc(&d));
        // out of bounds
        d["answer_key"]["points"] = json!([{"x": 99, "y": 2}]);
        assert!(validate_doc(&d).iter().any(|i| i.code == "answer_bounds"));

        // leakage: teaching text reveals answer coordinate
        let mut d = board_doc();
        d["content"] = json!([{"type": "markdown", "text": "答案是 B3 和 C2，照着标。"}]);
        let issues = validate_doc(&d);
        assert!(issues.iter().any(|i| i.code == "answer_leakage"), "{:?}", issues);
    }

    #[test]
    fn validation_covers_choice_regions_canvas_text_and_rendercheck() {
        let ch = normalize_doc(&json!({
            "task": "选出正确答案",
            "content": [{"type": "callout", "tone": "info", "text": "先看概念说明。"}],
            "interaction": {"type": "choice", "options": ["甲", "乙", "丙"]},
            "answer_key": {"choice": "B"}
        }));
        assert_eq!(ch["answer_key"]["choice"], "乙");
        assert!(validate_doc(&ch).is_empty(), "{:?}", validate_doc(&ch));
        assert!(render_check(&ch).ok);

        let rg = normalize_doc(&json!({
            "task": "点出图中正确区域",
            "scene": {
                "kind": "regions", "width": 320, "height": 200,
                "backgroundSvg": "<svg viewBox='0 0 320 200'><rect x='10' y='10' width='100' height='80' fill='#334'/><circle cx='220' cy='100' r='40' fill='#556'/></svg>",
                "regions": [
                    {"id": "a", "label": "A", "x": 10, "y": 10, "w": 100, "h": 80},
                    {"id": "b", "label": "B", "x": 180, "y": 60, "w": 80, "h": 80}
                ]
            },
            "content": [],
            "interaction": {"type": "regions", "multi": false},
            "answer_key": {"regions": ["a"]}
        }));
        assert!(validate_doc(&rg).is_empty(), "{:?}", validate_doc(&rg));
        assert!(render_check(&rg).ok);

        let cv = normalize_doc(&json!({
            "task": "画出受力示意",
            "scene": {"kind": "canvas", "width": 360, "height": 240},
            "content": [{"type": "markdown", "text": "在画布上画出示意。"}],
            "interaction": {"type": "canvas"},
            "answer_key": {"rubric": ["画出方向", "标出大小"]}
        }));
        assert!(validate_doc(&cv).is_empty(), "{:?}", validate_doc(&cv));

        let tx = normalize_doc(&json!({
            "task": "写出你的推理",
            "content": [{"type": "markdown", "text": "说明步骤。"}],
            "interaction": {"type": "text"},
            "answer_key": {"key_points": ["步骤完整", "结论清楚"]}
        }));
        assert!(validate_doc(&tx).is_empty(), "{:?}", validate_doc(&tx));
    }

    #[test]
    fn svg_normalization_fixes_open_path_fill_and_requires_viewbox() {
        let s = normalize_svg("<svg width='200' height='100'><path d='M10 10 L50 10 L50 50' stroke='#9CC6D2'/></svg>");
        assert!(s.contains("viewBox=\"0 0 200 100\""), "{}", s);
        assert!(s.contains("fill=\"none\""), "{}", s);
        assert!(!s.contains("<script"));
        let bad = normalize_svg("<svg><path d='M0 0 L10 10'/></svg>");
        assert!(validate_doc(&normalize_doc(&json!({
            "task": "看图", "content": [{"type":"svg","svg":bad}],
            "interaction": {"type":"text"}, "answer_key": {"rubric":["a"]}
        })))
        .iter()
        .any(|i| i.code == "svg_viewbox"));
    }

    #[test]
    fn legacy_conversion_and_fallback_are_valid_and_safe() {
        let d = from_legacy("<p>旧板书</p>", &json!({
            "type":"board","size":9,"stones":[[2,2,"w"],[3,3,"b"]],
            "answer":[[2,4]],"multi":false
        }));
        assert!(validate_doc(&d).is_empty(), "{:?}", validate_doc(&d));
        assert_eq!(d["scene"]["pieces"][0]["side"], "white");
        assert!(render_check(&d).ok);
        assert!(d["content"].as_array().unwrap().iter().any(|c| c["type"] == "html"));

        let fb = fallback_doc("能下完一盘", "数气", None);
        assert!(validate_doc(&fb).is_empty(), "{:?}", validate_doc(&fb));
        assert_eq!(fb["interaction"]["type"], "text");
        assert_ne!(fb["interaction"]["type"], "board");
        assert!(fb["degraded"].as_bool().unwrap_or(false));
    }

    #[test]
    fn degraded_fallback_never_contains_unrelated_board() {
        for item in ["在棋盘上标出星位", "写五个句子", "画出电路图", "数清这一块的气"] {
            let fb = fallback_doc("目标", item, None);
            assert_eq!(fb["interaction"]["type"], "text");
            assert!(fb.get("scene").is_none());
            assert!(validate_doc(&fb).is_empty(), "{:?}", validate_doc(&fb));
        }
    }
}
