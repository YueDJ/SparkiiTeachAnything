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
