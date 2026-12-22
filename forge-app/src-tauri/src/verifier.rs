//! 确定性判定：棋盘（单点/多点/预置子/坐标合法性）与带答案键的选择题本地判分。
//! 文本题与非确定性任务返回 None，仍交给 LLM 判定。

use serde_json::Value;

pub const VERIFIER_BOARD: &str = "board-v1";
pub const VERIFIER_CHOICE: &str = "choice-v1";

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub passed: bool,
    pub verifier: String,
    /// 本地可读判定说明（离线时直接作为反馈/说明）。
    pub reason: String,
}

fn get_u64(v: &Value) -> Option<u64> {
    v.as_u64()
}

fn points(v: &Value) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let Some(arr) = v.as_array() else {
        return out;
    };
    let nested = arr.first().map(|x| x.is_array()).unwrap_or(false);
    if nested {
        for p in arr {
            if let Some(a) = p.as_array() {
                if let (Some(r), Some(c)) = (
                    a.first().and_then(get_u64),
                    a.get(1).and_then(get_u64),
                ) {
                    out.push((r, c));
                }
            }
        }
    } else if let (Some(r), Some(c)) = (
        arr.first().and_then(get_u64),
        arr.get(1).and_then(get_u64),
    ) {
        out.push((r, c));
    }
    out
}

fn coord(r: u64, c: u64) -> String {
    if c < 26 {
        format!("{}{}", (b'A' + c as u8) as char, r + 1)
    } else {
        format!("({},{})", r, c)
    }
}

fn coord_list(pts: &[(u64, u64)]) -> String {
    if pts.is_empty() {
        return "（无）".into();
    }
    pts.iter().map(|&(r, c)| coord(r, c)).collect::<Vec<_>>().join(" ")
}

/// 解析 A1 记法（D4 / d4），返回 (r, c)（0-based）或错误说明。
pub fn parse_coord(token: &str, size: u64) -> Result<(u64, u64), String> {
    let t = token.trim();
    if t.is_empty() {
        return Err("坐标为空".into());
    }
    let mut chars = t.chars();
    let col_c = chars.next().ok_or_else(|| format!("坐标格式不对：{}", t))?;
    let rest: String = chars.collect();
    if !col_c.is_ascii_alphabetic() || rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("坐标格式不对：{}", t));
    }
    let col = (col_c.to_ascii_uppercase() as u8 - b'A') as u64;
    let row_num: u64 = rest.parse().map_err(|_| format!("坐标格式不对：{}", t))?;
    if row_num == 0 || row_num > size || col >= size {
        return Err(format!(
            "坐标不合法：{} 超出 {} 路棋盘范围（列 A-{}，行 1-{}）",
            t,
            size,
            (b'A' + (size.saturating_sub(1)) as u8) as char,
            size
        ));
    }
    Ok((row_num - 1, col))
}

/// 把用户输入的坐标文本拆成点集；任一非法/重复坐标都给出明确失败原因。
fn parse_user_points(did: &str, size: u64) -> Result<Vec<(u64, u64)>, String> {
    let cleaned = did
        .replace(['，', '；', '、', ',', ';'], " ");
    let mut out: Vec<(u64, u64)> = Vec::new();
    for tok in cleaned.split_whitespace() {
        let p = parse_coord(tok, size)?;
        if out.contains(&p) {
            return Err(format!("重复标记：{}", coord(p.0, p.1)));
        }
        out.push(p);
    }
    Ok(out)
}

fn verify_board(control: &Value, did: &str) -> Option<Verdict> {
    let size = control
        .get("size")
        .and_then(|x| x.as_u64())
        .filter(|n| (2..=19).contains(n))
        .unwrap_or(5);
    let answer_val = control.get("answer")?;
    let expected_raw = points(answer_val);
    let expected: Vec<(u64, u64)> = {
        let mut v: Vec<(u64, u64)> = expected_raw
            .into_iter()
            .filter(|&(r, c)| r < size && c < size)
            .collect();
        v.dedup();
        v
    };
    if expected.is_empty() {
        return None; // 没有可判定的答案键，交给 LLM
    }
    let multi = control
        .get("multi")
        .and_then(|x| x.as_bool())
        .unwrap_or(expected.len() > 1);

    // 用户坐标合法性
    let got = match parse_user_points(did, size) {
        Ok(p) => p,
        Err(e) => {
            return Some(Verdict {
                passed: false,
                verifier: VERIFIER_BOARD.into(),
                reason: e,
            })
        }
    };
    if got.is_empty() {
        return Some(Verdict {
            passed: false,
            verifier: VERIFIER_BOARD.into(),
            reason: "还没有在棋盘上标出位置".into(),
        });
    }
    // 预置子位置不能再落子/标记
    if let Some(stones) = control.get("stones").and_then(|x| x.as_array()) {
        for s in stones {
            if let Some(a) = s.as_array() {
                if let (Some(r), Some(c)) = (
                    a.first().and_then(get_u64),
                    a.get(1).and_then(get_u64),
                ) {
                    if got.contains(&(r, c)) {
                        return Some(Verdict {
                            passed: false,
                            verifier: VERIFIER_BOARD.into(),
                            reason: format!("该位置已有棋子：{}", coord(r, c)),
                        });
                    }
                }
            }
        }
    }

    if !multi && expected.len() == 1 {
        if got.len() != 1 {
            return Some(Verdict {
                passed: false,
                verifier: VERIFIER_BOARD.into(),
                reason: format!(
                    "本题只要求一个点，你标了 {} 个：{}",
                    got.len(),
                    coord_list(&got)
                ),
            });
        }
        let passed = got[0] == expected[0];
        return Some(Verdict {
            passed,
            verifier: VERIFIER_BOARD.into(),
            reason: if passed {
                format!("标对了：{}", coord(expected[0].0, expected[0].1))
            } else {
                format!(
                    "标错了：你标 {}，应为 {}",
                    coord(got[0].0, got[0].1),
                    coord(expected[0].0, expected[0].1)
                )
            },
        });
    }

    let missing: Vec<(u64, u64)> = expected
        .iter()
        .copied()
        .filter(|p| !got.contains(p))
        .collect();
    let extra: Vec<(u64, u64)> = got
        .iter()
        .copied()
        .filter(|p| !expected.contains(p))
        .collect();
    let passed = missing.is_empty() && extra.is_empty();
    let reason = if passed {
        format!("标对了 {} 个点：{}", expected.len(), coord_list(&expected))
    } else {
        let mut parts: Vec<String> = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("漏标：{}", coord_list(&missing)));
        }
        if !extra.is_empty() {
            parts.push(format!("多标：{}", coord_list(&extra)));
        }
        format!("未全对（{}）", parts.join("；"))
    };
    Some(Verdict {
        passed,
        verifier: VERIFIER_BOARD.into(),
        reason,
    })
}

/// 把 choice 的答案键（选项文本 / 选项下标 / A-Z 字母）解析为规范选项文本。
pub fn resolve_choice_answer(options: &[String], raw: &Value) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    match raw {
        Value::Number(n) => {
            let idx = n.as_u64()? as usize;
            options.get(idx).cloned()
        }
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return None;
            }
            if let Some(exact) = options.iter().find(|o| o.trim() == t) {
                return Some(exact.clone());
            }
            // A/B/C/D 字母键：A -> 下标 0
            if t.chars().count() == 1 {
                let ch = t.chars().next()?.to_ascii_uppercase();
                if ch.is_ascii_alphabetic() {
                    let idx = (ch as u8 - b'A') as usize;
                    if let Some(o) = options.get(idx) {
                        return Some(o.clone());
                    }
                }
            } else if let Ok(idx) = t.parse::<usize>() {
                if let Some(o) = options.get(idx) {
                    return Some(o.clone());
                }
            }
            None
        }
        _ => None,
    }
}

fn normalize_choice(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c })
        .collect()
}

fn verify_choice(control: &Value, did: &str) -> Option<Verdict> {
    let options: Vec<String> = control
        .get("options")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if options.is_empty() {
        return None;
    }
    let raw_answer = control.get("answer")?;
    let expected = resolve_choice_answer(&options, raw_answer)?;
    let got_raw = did.trim();
    if got_raw.is_empty() {
        return Some(Verdict {
            passed: false,
            verifier: VERIFIER_CHOICE.into(),
            reason: "还没有选择选项".into(),
        });
    }
    let expected_norm = normalize_choice(&expected);
    let got_norm = normalize_choice(got_raw);
    let passed = got_norm == expected_norm
        || (got_norm.chars().count() == 1
            && got_norm.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
            && (got_norm.chars().next().unwrap() as u8 - b'a') as usize
                == options.iter().position(|o| o.trim() == expected).unwrap_or(usize::MAX));
    Some(Verdict {
        passed,
        verifier: VERIFIER_CHOICE.into(),
        reason: if passed {
            format!("选对了：{}", expected)
        } else {
            format!("选错了：你选 {}，应为 {}", got_raw, expected)
        },
    })
}

/// 返回 Some 表示本地可确定性判定；None 表示交给 LLM。
pub fn verify(control: &Value, did: &str) -> Option<Verdict> {
    match control.get("type").and_then(|x| x.as_str()) {
        Some("board") => verify_board(control, did),
        Some("choice") => verify_choice(control, did),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn board_single_point_right_wrong_and_illegal_coords() {
        let c = json!({"type":"board","size":5,"stones":[[1,2],[2,3]],"answer":[[2,2]],"multi":false});
        let ok = verify(&c, "C3").unwrap();
        assert!(ok.passed);
        assert_eq!(ok.verifier, "board-v1");
        let wrong = verify(&c, "D4").unwrap();
        assert!(!wrong.passed);
        assert!(wrong.reason.contains("应为 C3"));
        // 非法坐标：超出棋盘 / 格式错误 / 落在预置子上
        let bad = verify(&c, "Z9").unwrap();
        assert!(!bad.passed && bad.reason.contains("不合法"));
        let bad2 = verify(&c, "hello").unwrap();
        assert!(!bad2.passed && bad2.reason.contains("格式"));
        let stone = verify(&c, "C2").unwrap();
        assert!(!stone.passed && stone.reason.contains("已有棋子"));
        // 单点题标了多个点
        let multi = verify(&c, "C3 D4").unwrap();
        assert!(!multi.passed && multi.reason.contains("只要求一个点"));
    }

    #[test]
    fn board_multi_point_full_and_partial() {
        let c = json!({"type":"board","size":19,"stones":[],"answer":[[3,3],[9,9],[15,15]],"multi":true});
        let dup = verify(&c, "D4 D4 J10").unwrap();
        assert!(!dup.passed && dup.reason.contains("重复"));
        let ok = verify(&c, "D4 J10 P16").unwrap();
        assert!(ok.passed, "{}", ok.reason);
        let partial = verify(&c, "D4 J10").unwrap();
        assert!(!partial.passed && partial.reason.contains("漏标") && partial.reason.contains("P16"));
        let extra = verify(&c, "D4 J10 P16 A1").unwrap();
        assert!(!extra.passed && extra.reason.contains("多标"));
        let illegal = verify(&c, "D4 T20").unwrap();
        assert!(!illegal.passed && illegal.reason.contains("不合法"));
        // 中文/小写分隔也接受
        let cn = verify(&c, "d4、j10、p16").unwrap();
        assert!(cn.passed);
    }

    #[test]
    fn board_without_answer_is_not_gradable_locally() {
        let c = json!({"type":"board","size":9,"answer":[]});
        assert!(verify(&c, "D4").is_none());
    }

    #[test]
    fn choice_with_answer_key_grades_locally() {
        let c = json!({"type":"choice","options":["一路扳","二路爬","脱先"],"answer":"二路爬"});
        assert!(verify(&c, "二路爬").unwrap().passed);
        let wrong = verify(&c, "脱先").unwrap();
        assert!(!wrong.passed && wrong.reason.contains("应为 二路爬"));
        // 字母键 A/B/C
        let letter = json!({"type":"choice","options":["甲","乙","丙"],"answer":"B"});
        assert!(verify(&letter, "乙").unwrap().passed);
        assert!(verify(&letter, "B").unwrap().passed);
        assert!(!verify(&letter, "甲").unwrap().passed);
        // 无答案键 -> 不本地判
        let no_key = json!({"type":"choice","options":["甲","乙"]});
        assert!(verify(&no_key, "甲").is_none());
        // 文本题 -> 不本地判
        assert!(verify(&json!({"type":"text"}), "任何答案").is_none());
    }
}

// ---------------------------------------------------------------- ArtboardDoc generic verifier

fn norm_side(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "b" | "black" | "黑" | "黑方" | "黑棋" | "黑子" => "black".into(),
        "w" | "white" | "白" | "白方" | "白棋" | "白子" => "white".into(),
        "r" | "red" | "红" | "红方" | "红棋" | "红子" => "red".into(),
        "blue" | "蓝" | "蓝方" => "blue".into(),
        other => other.to_string(),
    }
}

fn parse_coord_wh(token: &str, w: u64, h: u64) -> Result<(u64, u64), String> {
    let t = token.trim();
    if t.is_empty() {
        return Err("坐标为空".into());
    }
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0usize;
    while i < chars.len() && chars[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == 0 || i > 2 {
        return Err(format!("坐标格式不对：{}", t));
    }
    let letters: String = chars[..i].iter().collect();
    let col = if i == 1 {
        (letters.chars().next().unwrap().to_ascii_uppercase() as u8 - b'A') as u64
    } else {
        // Spreadsheet-style AA.. up to 40 cols
        let mut n = 0u64;
        for c in letters.chars() {
            n = n * 26 + (c.to_ascii_uppercase() as u8 - b'A') as u64 + 1;
        }
        n.saturating_sub(1)
    };
    let rest: String = chars[i..].iter().collect();
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("坐标格式不对：{}", t));
    }
    let row_num: u64 = rest.parse().map_err(|_| format!("坐标格式不对：{}", t))?;
    if row_num == 0 || row_num > h || col >= w {
        return Err(format!(
            "坐标不合法：{} 超出 {}×{} 棋盘范围（列 A-{}，行 1-{}）",
            t, w, h,
            (b'A' + (w.saturating_sub(1)) as u8) as char,
            h
        ));
    }
    Ok((col, row_num - 1))
}

fn split_did_tokens(did: &str) -> Vec<String> {
    did.replace(['，', '；', '、', ',', ';'], " ")
        .split_whitespace()
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct PickPoint {
    x: u64,
    y: u64,
    side: String,
    typ: String,
}

fn parse_pick_token(tok: &str, w: u64, h: u64) -> Result<PickPoint, String> {
    let t = tok.trim();
    let mut side = String::new();
    let mut typ = String::new();
    let coord_part: String;
    if let Some(pos) = t.find('(') {
        let coord = &t[..pos];
        let rest = t[pos + 1..].trim_end_matches(')');
        let mut parts = rest.split([':', '=', '/']);
        side = parts.next().unwrap_or("").trim().to_string();
        typ = parts.next().unwrap_or("").trim().to_string();
        coord_part = coord.trim().to_string();
    } else if let Some(pos) = t.find('@') {
        side = t[..pos].trim().to_string();
        coord_part = t[pos + 1..].trim().to_string();
    } else if let Some(pos) = t.find(':') {
        coord_part = t[..pos].trim().to_string();
        side = t[pos + 1..].trim().to_string();
    } else {
        coord_part = t.to_string();
    }
    let side = if side.is_empty() { String::new() } else { norm_side(&side) };
    let (x, y) = parse_coord_wh(&coord_part, w, h)?;
    Ok(PickPoint { x, y, side, typ })
}

fn parse_pick_json(did: &str) -> Option<Vec<PickPoint>> {
    let v: Value = serde_json::from_str(did.trim()).ok()?;
    let arr = v
        .get("picks")
        .or_else(|| v.get("points"))
        .or_else(|| v.get("moves"))
        .and_then(|x| x.as_array())
        .cloned()?;
    let mut out = Vec::new();
    for p in arr {
        let x = p.get("x").or_else(|| p.get("c")).and_then(|v| v.as_u64())?;
        let y = p.get("y").or_else(|| p.get("r")).and_then(|v| v.as_u64())?;
        let side = p.get("side").and_then(|v| v.as_str()).map(norm_side).unwrap_or_default();
        let typ = p.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string();
        out.push(PickPoint { x, y, side, typ });
    }
    Some(out)
}

fn parse_moves(did: &str, w: u64, h: u64) -> Result<Vec<((u64, u64), (u64, u64))>, String> {
    let cleaned = did.replace(['，', '；'], " ").replace(';', " ");
    let mut out = Vec::new();
    for tok in cleaned.split(|c: char| c == ',' || c.is_whitespace()) {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let parts: Vec<&str> = if t.contains("->") {
            t.split("->").collect()
        } else if t.contains('>') {
            t.split('>').collect()
        } else if t.contains('→') {
            t.split('→').collect()
        } else if t.contains('-') && t.matches('-').count() == 1 {
            t.split('-').collect()
        } else {
            return Err(format!("走法格式不对：{}（应如 E2->E4）", t));
        };
        if parts.len() != 2 {
            return Err(format!("走法格式不对：{}", t));
        }
        let a = parse_coord_wh(parts[0], w, h)?;
        let b = parse_coord_wh(parts[1], w, h)?;
        out.push((a, b));
    }
    Ok(out)
}

fn verify_doc_board(doc: &Value, did: &str) -> Option<Verdict> {
    let inter = doc.get("interaction")?;
    let scene = doc.get("scene")?;
    let w = scene.get("w").and_then(|x| x.as_u64()).unwrap_or(9);
    let h = scene.get("h").and_then(|x| x.as_u64()).unwrap_or(w);
    let ak = doc.get("answer_key")?;
    let verifier_id = doc
        .get("verifier")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("board-v2")
        .to_string();
    let mode = inter.get("mode").and_then(|x| x.as_str()).unwrap_or("mark");

    if mode == "move" || ak.get("moves").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
        let expected: Vec<((u64, u64), (u64, u64))> = ak
            .get("moves")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        let f = m.get("from")?;
                        let t = m.get("to")?;
                        Some((
                            (f.get("x")?.as_u64()?, f.get("y")?.as_u64()?),
                            (t.get("x")?.as_u64()?, t.get("y")?.as_u64()?),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if expected.is_empty() {
            return None;
        }
        let got = match parse_moves(did, w, h) {
            Ok(v) => v,
            Err(e) => return Some(Verdict { passed: false, verifier: verifier_id, reason: e }),
        };
        if got.is_empty() {
            return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有走出一步".into() });
        }
        let mut missing = Vec::new();
        for e in &expected {
            if !got.contains(e) {
                missing.push(format!("{}->{}", coord(e.0 .0, e.0 .1), coord(e.1 .0, e.1 .1)));
            }
        }
        let extra: Vec<String> = got
            .iter()
            .filter(|g| !expected.contains(g))
            .map(|(a, b)| format!("{}->{}", coord(a.0, a.1), coord(b.0, b.1)))
            .collect();
        let passed = missing.is_empty() && extra.is_empty();
        let reason = if passed {
            format!("走对了：{}", got.iter().map(|(a, b)| format!("{}->{}", coord(a.0, a.1), coord(b.0, b.1))).collect::<Vec<_>>().join(" "))
        } else {
            let mut parts = Vec::new();
            if !missing.is_empty() { parts.push(format!("漏走：{}", missing.join(" "))); }
            if !extra.is_empty() { parts.push(format!("多走：{}", extra.join(" "))); }
            format!("未全对（{}）", parts.join("；"))
        };
        return Some(Verdict { passed, verifier: verifier_id, reason });
    }

    let expected_pts: Vec<Value> = ak.get("points").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if expected_pts.is_empty() {
        return None;
    }
    let expected: Vec<PickPoint> = expected_pts
        .iter()
        .filter_map(|p| {
            Some(PickPoint {
                x: p.get("x")?.as_u64()?,
                y: p.get("y")?.as_u64()?,
                side: p
                    .get("side")
                    .and_then(|s| s.as_str())
                    .map(norm_side)
                    .unwrap_or_default(),
                typ: p.get("type").and_then(|s| s.as_str()).unwrap_or("").to_string(),
            })
        })
        .collect();
    if expected.is_empty() {
        return None;
    }
    let got: Vec<PickPoint> = if did.trim().starts_with('{') {
        match parse_pick_json(did) {
            Some(v) => v,
            None => return Some(Verdict { passed: false, verifier: verifier_id, reason: "作答格式无法解析".into() }),
        }
    } else {
        let toks = split_did_tokens(did);
        let mut out = Vec::new();
        for t in toks {
            match parse_pick_token(&t, w, h) {
                Ok(p) => out.push(p),
                Err(e) => return Some(Verdict { passed: false, verifier: verifier_id, reason: e }),
            }
        }
        out
    };
    if got.is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有在棋盘上作答".into() });
    }
    // reject duplicates
    for i in 0..got.len() {
        for j in (i + 1)..got.len() {
            if got[i].x == got[j].x && got[i].y == got[j].y {
                return Some(Verdict {
                    passed: false,
                    verifier: verifier_id,
                    reason: format!("重复标记：{}", coord(got[i].x, got[i].y)),
                });
            }
        }
    }
    // preset occupancy check for marking/placement tasks (legacy semantics)
    if matches!(mode, "mark" | "place") {
        let occ_policy = inter.get("occupiedPolicy").and_then(|x| x.as_str()).unwrap_or("block");
        if occ_policy != "allow" {
            if let Some(pieces) = scene.get("pieces").and_then(|x| x.as_array()) {
                for p in pieces {
                    let px = p.get("x").and_then(|x| x.as_u64());
                    let py = p.get("y").and_then(|x| x.as_u64());
                    if let (Some(px), Some(py)) = (px, py) {
                        if got.iter().any(|g| g.x == px && g.y == py) {
                            return Some(Verdict {
                                passed: false,
                                verifier: verifier_id,
                                reason: format!("该位置已有棋子：{}", coord(px, py)),
                            });
                        }
                    }
                }
            }
        }
    }
    let matches = |e: &PickPoint, g: &PickPoint| -> bool {
        if e.x != g.x || e.y != g.y {
            return false;
        }
        if !e.side.is_empty() && e.side != g.side {
            return false;
        }
        if !e.typ.is_empty() && e.typ != g.typ && e.typ != norm_side(&g.typ) && norm_side(&e.typ) != g.typ && norm_side(&e.typ) != g.side {
            return false;
        }
        true
    };
    let multi = inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false) || expected.len() > 1;
    if !multi && expected.len() == 1 {
        if got.len() != 1 {
            return Some(Verdict {
                passed: false,
                verifier: verifier_id,
                reason: format!("本题只要求一个位置，你标了 {} 个：{}", got.len(), got.iter().map(|p| coord(p.x, p.y)).collect::<Vec<_>>().join(" ")),
            });
        }
        let passed = matches(&expected[0], &got[0]);
        return Some(Verdict {
            passed,
            verifier: verifier_id,
            reason: if passed {
                format!("答对了：{}", coord(expected[0].x, expected[0].y))
            } else {
                format!(
                    "答错了：你答 {}，应为 {}",
                    coord(got[0].x, got[0].y),
                    coord(expected[0].x, expected[0].y)
                )
            },
        });
    }
    let missing: Vec<&PickPoint> = expected.iter().filter(|e| !got.iter().any(|g| matches(e, g))).collect();
    let extra: Vec<&PickPoint> = got.iter().filter(|g| !expected.iter().any(|e| matches(e, g))).collect();
    let passed = missing.is_empty() && extra.is_empty();
    let reason = if passed {
        format!("答对了 {} 个位置：{}", expected.len(), expected.iter().map(|p| coord(p.x, p.y)).collect::<Vec<_>>().join(" "))
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("漏标：{}", missing.iter().map(|p| coord(p.x, p.y)).collect::<Vec<_>>().join(" ")));
        }
        if !extra.is_empty() {
            parts.push(format!("多标：{}", extra.iter().map(|p| coord(p.x, p.y)).collect::<Vec<_>>().join(" ")));
        }
        format!("未全对（{}）", parts.join("；"))
    };
    Some(Verdict { passed, verifier: verifier_id, reason })
}

fn verify_doc_regions(doc: &Value, did: &str) -> Option<Verdict> {
    let ak = doc.get("answer_key")?;
    let expected: Vec<String> = ak
        .get("regions")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
        .unwrap_or_default();
    if expected.is_empty() {
        return None;
    }
    let verifier_id = doc
        .get("verifier")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("regions-v1")
        .to_string();
    let got: Vec<String> = if did.trim().starts_with('{') {
        serde_json::from_str::<Value>(did.trim())
            .ok()
            .and_then(|v| v.get("regions").and_then(|x| x.as_array()).cloned())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    } else {
        split_did_tokens(did)
    };
    if got.is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有选择区域".into() });
    }
    let label_of = |id: &str| -> String {
        doc.get("scene")
            .and_then(|s| s.get("regions"))
            .and_then(|r| r.as_array())
            .and_then(|a| {
                a.iter().find(|r| {
                    r.get("id").and_then(|x| x.as_str()) == Some(id)
                        || r.get("label").and_then(|x| x.as_str()) == Some(id)
                })
            })
            .and_then(|r| r.get("label").and_then(|x| x.as_str()))
            .map(|s| s.to_string())
            .unwrap_or_else(|| id.to_string())
    };
    let missing: Vec<&String> = expected.iter().filter(|e| !got.contains(e)).collect();
    let extra: Vec<&String> = got.iter().filter(|g| !expected.contains(g)).collect();
    let passed = missing.is_empty() && extra.is_empty();
    let reason = if passed {
        format!("选对了区域：{}", expected.iter().map(|x| label_of(x)).collect::<Vec<_>>().join("、"))
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("漏选：{}", missing.iter().map(|x| label_of(x)).collect::<Vec<_>>().join("、")));
        }
        if !extra.is_empty() {
            parts.push(format!("多选：{}", extra.iter().map(|x| label_of(x)).collect::<Vec<_>>().join("、")));
        }
        format!("未全对（{}）", parts.join("；"))
    };
    Some(Verdict { passed, verifier: verifier_id, reason })
}

fn verify_doc_choice(doc: &Value, did: &str) -> Option<Verdict> {
    let inter = doc.get("interaction")?;
    let options: Vec<String> = inter
        .get("options")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
        .unwrap_or_default();
    if options.is_empty() {
        return None;
    }
    let ak = doc.get("answer_key")?;
    let multi = inter.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
    let verifier_id = doc
        .get("verifier")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("choice-v1")
        .to_string();
    let norm = |s: &str| -> String {
        s.trim()
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c })
            .collect()
    };
    if multi {
        let expected: Vec<String> = ak
            .get("choices")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if expected.is_empty() {
            return None;
        }
        let raw = did.trim();
        let mut got: Vec<String> = split_did_tokens(raw);
        if raw.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(raw) {
                if let Some(a) = v.get("choices").and_then(|x| x.as_array()) {
                    got = a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
                }
            }
        } else {
            // also split plain "、" / "," without spaces
            got = raw
                .split(['、', ',', '，', ';', '；'])
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect();
        }
        let resolved: Vec<String> = got
            .iter()
            .filter_map(|t| resolve_choice_answer(&options, &Value::String(t.clone())).or_else(|| Some(t.clone())))
            .collect();
        let missing: Vec<&String> = expected.iter().filter(|e| !resolved.iter().any(|g| norm(g) == norm(e))).collect();
        let extra: Vec<&String> = resolved.iter().filter(|g| !expected.iter().any(|e| norm(e) == norm(g))).collect();
        let passed = missing.is_empty() && extra.is_empty();
        return Some(Verdict {
            passed,
            verifier: verifier_id,
            reason: if passed {
                format!("选对了：{}", expected.join("、"))
            } else {
                format!("选错了：你选 {}，应为 {}", resolved.join("、"), expected.join("、"))
            },
        });
    }
    let expected = ak.get("choice").and_then(|x| x.as_str()).or_else(|| {
        ak.get("choice").and_then(|x| x.as_str())
    })?;
    let expected = expected.trim();
    if expected.is_empty() {
        return None;
    }
    if did.trim().is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有选择选项".into() });
    }
    let resolved_got = if did.trim().starts_with('{') {
        serde_json::from_str::<Value>(did.trim())
            .ok()
            .and_then(|v| v.get("choice").and_then(|x| x.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| did.trim().to_string())
    } else {
        did.trim().to_string()
    };
    let passed = norm(&resolved_got) == norm(expected)
        || resolve_choice_answer(&options, &Value::String(resolved_got.clone()))
            .map(|x| norm(&x) == norm(expected))
            .unwrap_or(false);
    Some(Verdict {
        passed,
        verifier: verifier_id,
        reason: if passed {
            format!("选对了：{}", expected)
        } else {
            format!("选错了：你选 {}，应为 {}", resolved_got, expected)
        },
    })
}

/// Generic ArtboardDoc verifier (deterministic for board/regions/choice; None for open text/code/canvas rubrics).
fn verify_doc_order(doc: &Value, did: &str) -> Option<Verdict> {
    let inter = doc.get("interaction")?;
    let ak = doc.get("answer_key")?;
    let expected: Vec<String> = ak
        .get("order")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
        .unwrap_or_default();
    if expected.is_empty() {
        return None;
    }
    let verifier_id = doc
        .get("verifier")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("order-v1")
        .to_string();
    let got: Vec<String> = if did.trim().starts_with('{') {
        serde_json::from_str::<Value>(did.trim())
            .ok()
            .and_then(|v| v.get("order").and_then(|x| x.as_array()).cloned())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect())
            .unwrap_or_default()
    } else {
        did.split(['→', ',', '，', ';', '；'])
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    };
    if got.is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有排出顺序".into() });
    }
    let passed = got == expected;
    let reason = if passed {
        format!("顺序正确：{}", expected.join(" → "))
    } else {
        let missing: Vec<&String> = expected.iter().filter(|e| !got.contains(e)).collect();
        let extra: Vec<&String> = got.iter().filter(|g| !expected.contains(g)).collect();
        let mut parts = Vec::new();
        if !missing.is_empty() { parts.push(format!("缺少：{}", missing.iter().map(|x| x.as_str()).collect::<Vec<_>>().join("、"))); }
        if !extra.is_empty() { parts.push(format!("多出：{}", extra.iter().map(|x| x.as_str()).collect::<Vec<_>>().join("、"))); }
        if parts.is_empty() { parts.push("顺序不对".into()); }
        format!("顺序不对（{}），你排的是 {}", parts.join("；"), got.join(" → "))
    };
    let _ = inter;
    Some(Verdict { passed, verifier: verifier_id, reason })
}

fn verify_doc_table(doc: &Value, did: &str) -> Option<Verdict> {
    let ak = doc.get("answer_key")?;
    let expected: Vec<(u64, u64, String)> = ak
        .get("cells")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter().filter_map(|c| Some((
                c.get("r")?.as_u64()?,
                c.get("c")?.as_u64()?,
                c.get("value")?.as_str()?.trim().to_string(),
            ))).collect()
        })
        .unwrap_or_default();
    if expected.is_empty() {
        return None;
    }
    let verifier_id = doc.get("verifier").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("table-v1").to_string();
    let got: Vec<(u64, u64, String)> = if did.trim().starts_with('{') {
        serde_json::from_str::<Value>(did.trim()).ok()
            .and_then(|v| v.get("cells").and_then(|x| x.as_array()).cloned())
            .map(|a| a.iter().filter_map(|c| Some((
                c.get("r")?.as_u64()?,
                c.get("c")?.as_u64()?,
                c.get("value")?.as_str()?.trim().to_string(),
            ))).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    if got.is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有填写表格".into() });
    }
    let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c }).collect::<String>();
    let value_of = |r: u64, c: u64| got.iter().find(|(gr, gc, _)| *gr == r && *gc == c).map(|(_, _, v)| v.clone());
    let mut missing = Vec::new();
    let mut wrong = Vec::new();
    for (r, c, exp) in &expected {
        match value_of(*r, *c) {
            None => missing.push(format!("{}{}", (b'A' + *c as u8) as char, r + 1)),
            Some(v) if norm(&v) != norm(exp) => wrong.push(format!("{}{}", (b'A' + *c as u8) as char, r + 1)),
            _ => {}
        }
    }
    let passed = missing.is_empty() && wrong.is_empty();
    let reason = if passed {
        format!("表格填写正确（{} 格）", expected.len())
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() { parts.push(format!("未填：{}", missing.join(" "))); }
        if !wrong.is_empty() { parts.push(format!("填错：{}", wrong.join(" "))); }
        format!("未全对（{}）", parts.join("；"))
    };
    Some(Verdict { passed, verifier: verifier_id, reason })
}

fn verify_doc_match(doc: &Value, did: &str) -> Option<Verdict> {
    let ak = doc.get("answer_key")?;
    let expected: Vec<(String, String)> = ak
        .get("pairs")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter().filter_map(|p| Some((
                p.get("left")?.as_str()?.trim().to_string(),
                p.get("right")?.as_str()?.trim().to_string(),
            ))).collect()
        })
        .unwrap_or_default();
    if expected.is_empty() {
        return None;
    }
    let verifier_id = doc.get("verifier").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("match-v1").to_string();
    let got: Vec<(String, String)> = if did.trim().starts_with('{') {
        serde_json::from_str::<Value>(did.trim()).ok()
            .and_then(|v| v.get("pairs").and_then(|x| x.as_array()).cloned())
            .map(|a| a.iter().filter_map(|p| Some((
                p.get("left")?.as_str()?.trim().to_string(),
                p.get("right")?.as_str()?.trim().to_string(),
            ))).collect())
            .unwrap_or_default()
    } else {
        did.split([';', '；', '\n'])
            .filter_map(|part| {
                let mut it = part.splitn(2, ['=', '→', '>', ':', '：']);
                let l = it.next()?.trim();
                let r = it.next()?.trim();
                if l.is_empty() || r.is_empty() { None } else { Some((l.to_string(), r.to_string())) }
            })
            .collect()
    };
    if got.is_empty() {
        return Some(Verdict { passed: false, verifier: verifier_id, reason: "还没有完成配对".into() });
    }
    let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c }).collect::<String>();
    let missing: Vec<&(String, String)> = expected.iter().filter(|(l, r)| !got.iter().any(|(gl, gr)| norm(gl) == norm(l) && norm(gr) == norm(r))).collect();
    let extra: Vec<&(String, String)> = got.iter().filter(|(l, r)| !expected.iter().any(|(el, er)| norm(l) == norm(el) && norm(r) == norm(er))).collect();
    let passed = missing.is_empty() && extra.is_empty();
    let fmt = |p: &(String, String)| format!("{}→{}", coord_str(&p.0), coord_str(&p.1));
    let reason = if passed {
        format!("配对正确（{} 对）", expected.len())
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() { parts.push(format!("漏配/配错：{}", missing.iter().map(|p| fmt(p)).collect::<Vec<_>>().join("；"))); }
        if !extra.is_empty() { parts.push(format!("多配：{}", extra.iter().map(|p| fmt(p)).collect::<Vec<_>>().join("；"))); }
        format!("未全对（{}）", parts.join("；"))
    };
    Some(Verdict { passed, verifier: verifier_id, reason })
}

fn coord_str(s: &str) -> String {
    if s.chars().count() > 24 { format!("{}…", s.chars().take(24).collect::<String>()) } else { s.to_string() }
}

pub fn verify_doc(doc: &Value, did: &str) -> Option<Verdict> {
    let inter = doc.get("interaction")?;
    match inter.get("type").and_then(|x| x.as_str()) {
        Some("board") => verify_doc_board(doc, did),
        Some("regions") => verify_doc_regions(doc, did),
        Some("choice") => verify_doc_choice(doc, did),
        Some("order") => verify_doc_order(doc, did),
        Some("table") => verify_doc_table(doc, did),
        Some("match") => verify_doc_match(doc, did),
        _ => None,
    }
}

#[cfg(test)]
mod phaseb_verifier_tests {
    use super::*;
    use crate::artboard;
    use serde_json::json;

    #[test]
    fn order_and_table_verifiers_grade_deterministically() {
        let order = artboard::normalize_doc(&json!({
            "task": "排序", "content": [{"type":"markdown","text":"按顺序点击。"}],
            "interaction": {"type":"order", "items": ["唐","秦","汉"]},
            "answer_key": {"order": ["秦","汉","唐"]}
        }));
        let ok = verify_doc(&order, "秦→汉→唐").unwrap();
        assert!(ok.passed && ok.verifier == "order-v1", "{}", ok.reason);
        let wrong = verify_doc(&order, "唐→秦→汉").unwrap();
        assert!(!wrong.passed && wrong.reason.contains("顺序"));

        let table = artboard::normalize_doc(&json!({
            "task": "填表", "content": [{"type":"markdown","text":"请填写。"}],
            "interaction": {"type":"table", "headers": ["姓名","部门"], "rows": [["",""]]},
            "answer_key": {"cells": [{"r":0,"c":0,"value":"张明"},{"r":0,"c":1,"value":"研发部"}]}
        }));
        let good = verify_doc(&table, r#"{"cells":[{"r":0,"c":0,"value":"张明"},{"r":0,"c":1,"value":"研发部"}]}"#).unwrap();
        assert!(good.passed && good.verifier == "table-v1", "{}", good.reason);
        let partial = verify_doc(&table, r#"{"cells":[{"r":0,"c":0,"value":"张明"}]}"#).unwrap();
        assert!(!partial.passed && partial.reason.contains("未填"));

        let mat = artboard::normalize_doc(&json!({
            "task": "把协议与所在层配对",
            "content": [{"type":"markdown","text":"先回忆每层典型协议。"}],
            "interaction": {"type":"match", "left": ["HTTP", "IP", "TCP"], "right": ["应用层", "网络层", "传输层"]},
            "answer_key": {"pairs": [{"left":"HTTP","right":"应用层"},{"left":"IP","right":"网络层"},{"left":"TCP","right":"应用层"}]}
        }));
        // note: allowReuse=true; answer intentionally has all three distinct? adjust expected right for TCP below via normalized table
        let _ = mat;
        let mat2 = artboard::normalize_doc(&json!({
            "task": "把协议与所在层配对",
            "content": [{"type":"markdown","text":"先回忆每层典型协议。"}],
            "interaction": {"type":"match", "left": ["HTTP", "IP", "TCP"], "right": ["应用层", "网络层", "传输层"]},
            "answer_key": {"pairs": [{"left":"HTTP","right":"应用层"},{"left":"IP","right":"网络层"},{"left":"TCP","right":"传输层"}]}
        }));
        let good_m = verify_doc(&mat2, r#"{"pairs":[{"left":"HTTP","right":"应用层"},{"left":"IP","right":"网络层"},{"left":"TCP","right":"传输层"}]}"#).unwrap();
        assert!(good_m.passed && good_m.verifier == "match-v1", "{}", good_m.reason);
        let bad_m = verify_doc(&mat2, r#"{"pairs":[{"left":"HTTP","right":"应用层"},{"left":"IP","right":"网络层"}]}"#).unwrap();
        assert!(!bad_m.passed && bad_m.reason.contains("未全对"));
    }
}

#[cfg(test)]
mod artboard_verifier_tests {
    use super::*;
    use crate::artboard;
    use serde_json::json;

    fn doc() -> Value {
        artboard::normalize_doc(&json!({
            "task":"标出两口气并说明",
            "scene":{"kind":"board","w":9,"h":9,"pieces":[{"x":2,"y":2,"type":"white","side":"white"}],
              "pieceTypes":[{"id":"white","side":"white","color":"white"},{"id":"black","side":"black","color":"black"}]},
            "content":[{"type":"markdown","text":"数气。"}],
            "interaction":{"type":"board","mode":"mark","multi":true},
            "answer_key":{"points":[[1,2],[2,1]]}
        }))
    }

    #[test]
    fn generic_board_verifier_accepts_coords_and_rejects_wrong() {
        let d = doc();
        let ok = verify_doc(&d, "B3 C2").unwrap();
        assert!(ok.passed, "{}", ok.reason);
        let partial = verify_doc(&d, "B3").unwrap();
        assert!(!partial.passed && partial.reason.contains("漏标"));
        let bad = verify_doc(&d, "Z9").unwrap();
        assert!(!bad.passed && bad.reason.contains("不合法"));
        let occupied = verify_doc(&d, "C3").unwrap();
        assert!(!occupied.passed && occupied.reason.contains("已有棋子"));
    }

    #[test]
    fn generic_board_verifier_checks_side_for_place_tasks() {
        let d = artboard::normalize_doc(&json!({
            "task":"在交叉点落一颗白子",
            "scene":{"kind":"board","w":9,"h":9,
              "pieceTypes":[{"id":"black","side":"black","color":"black"},{"id":"white","side":"white","color":"white"}],
              "pieces":[{"x":2,"y":2,"type":"black","side":"black"}]},
            "content":[{"type":"markdown","text":"白方落子。"}],
            "interaction":{"type":"board","mode":"place","sides":["black","white"],"canPickSides":true,"multi":false},
            "answer_key":{"points":[{"x":3,"y":3,"side":"white"}]}
        }));
        let right = verify_doc(&d, "D4(white)").unwrap();
        assert!(right.passed, "{}", right.reason);
        let wrong_side = verify_doc(&d, "D4(black)").unwrap();
        assert!(!wrong_side.passed);
        let wrong_pos = verify_doc(&d, "E5(white)").unwrap();
        assert!(!wrong_pos.passed);
    }

    #[test]
    fn generic_regions_and_multi_choice_verify() {
        let rg = artboard::normalize_doc(&json!({
            "task":"选出区域",
            "scene":{"kind":"regions","width":200,"height":120,
              "backgroundSvg":"<svg viewBox='0 0 200 120'><rect x='0' y='0' width='200' height='120' fill='#222'/></svg>",
              "regions":[{"id":"a","label":"甲","x":0,"y":0,"w":80,"h":80},{"id":"b","label":"乙","x":100,"y":0,"w":80,"h":80}]},
            "content":[],"interaction":{"type":"regions","multi":true},"answer_key":{"regions":["a","b"]}
        }));
        assert!(verify_doc(&rg, "a b").unwrap().passed);
        assert!(!verify_doc(&rg, "a").unwrap().passed);
        let mc = artboard::normalize_doc(&json!({
            "task":"多选", "content":[{"type":"markdown","text":"看看"}],
            "interaction":{"type":"choice","options":["甲","乙","丙"],"multi":true},
            "answer_key":{"choices":["甲","丙"]}
        }));
        assert!(verify_doc(&mc, "甲、丙").unwrap().passed);
        assert!(!verify_doc(&mc, "乙").unwrap().passed);
    }
}
