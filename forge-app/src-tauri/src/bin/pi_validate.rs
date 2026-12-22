//! Standalone ArtboardDoc validator for the Phase F Pi experiment.
//! Uses the exact product `artboard` module (normalize + design fields +
//! auto_redact_leak + validate_doc + render_check + leak_report) so the Pi
//! agent's local validate tool matches the harness acceptance path.
#[path = "../artboard.rs"]
mod artboard;

use serde_json::{json, Value};
use std::env;
use std::fs;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let doc_path = match args.get(1) {
        Some(p) => p.clone(),
        None => {
            eprintln!("usage: pi_validate <doc.json> [--input <input.json>] [--save <out.json>]");
            std::process::exit(2);
        }
    };
    let raw_text = match fs::read_to_string(&doc_path) {
        Ok(t) => t,
        Err(e) => {
            println!("{}", json!({"ok": false, "error": format!("cannot read {}: {}", doc_path, e)}));
            std::process::exit(1);
        }
    };
    let raw: Value = match serde_json::from_str(&raw_text) {
        Ok(v) => v,
        Err(e) => {
            println!("{}", json!({"ok": false, "error": format!("invalid JSON: {}", e)}));
            std::process::exit(1);
        }
    };
    let input_path = arg_value(&args, "--input").unwrap_or_else(|| {
        std::path::Path::new(&doc_path)
            .parent()
            .map(|p| p.join("input.json").to_string_lossy().to_string())
            .unwrap_or_else(|| "input.json".into())
    });
    let input: Value = fs::read_to_string(&input_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}));
    let direction = input.get("direction").and_then(|x| x.as_str()).unwrap_or("");
    let goal = input.get("goal").and_then(|x| x.as_str()).unwrap_or("");
    let item = input.get("item").and_then(|x| x.as_str()).unwrap_or("");

    let mut doc = artboard::normalize_doc(&raw);
    if !doc.get("design").map(|d| d.is_object()).unwrap_or(false) {
        doc["design"] = json!({});
    }
    if !item.trim().is_empty() {
        doc["design"]["item"] = json!(item);
    }
    if !goal.trim().is_empty() {
        doc["design"]["goal"] = json!(goal);
    }
    if !direction.trim().is_empty() {
        doc["design"]["direction"] = json!(direction);
    }
    if doc.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() && !item.trim().is_empty() {
        doc["task"] = json!(item);
    }
    let mut auto_redacted = false;
    if let Some(redacted) = artboard::auto_redact_leak(&doc) {
        doc = redacted;
        auto_redacted = true;
        if !doc.get("design").map(|d| d.is_object()).unwrap_or(false) {
            doc["design"] = json!({});
        }
        if !item.trim().is_empty() {
            doc["design"]["item"] = json!(item);
        }
        if !goal.trim().is_empty() {
            doc["design"]["goal"] = json!(goal);
        }
        if !direction.trim().is_empty() {
            doc["design"]["direction"] = json!(direction);
        }
    }
    let issues: Vec<Value> = artboard::validate_doc(&doc)
        .into_iter()
        .map(|i| json!({"code": i.code, "message": i.message}))
        .collect();
    let rc = artboard::render_check(&doc);
    let leak = artboard::leak_report(&doc, true);
    let ok = issues.is_empty() && rc.ok;
    if let Some(save_path) = arg_value(&args, "--save") {
        let text = serde_json::to_string_pretty(&doc).unwrap_or_default();
        if let Err(e) = fs::write(&save_path, text) {
            eprintln!("cannot write {}: {}", save_path, e);
        }
    }
    println!(
        "{}",
        json!({
            "ok": ok,
            "issue_count": issues.len(),
            "issues": issues,
            "render_check": {"ok": rc.ok, "issues": rc.issues, "summary": rc.summary},
            "leak": leak,
            "auto_redacted": auto_redacted
        })
    );
}
