//! The weekly summary for the family (spec/ai.md §1.11).
use super::client::{ClaudeClient, text_of};
use super::prompts::{SUMMARY_MAX_TOKENS, summary_prompt};
use super::settings::{AiSettings, WorkerAuth};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};

pub const MAX_CHARS: usize = 60000;

/// The JSON lines, keeping only the last 60 000 characters.
pub fn summary_lines(entries: &[Value]) -> String {
    let lines = entries.iter().map(|e| serde_json::to_string(e).unwrap_or_default()).collect::<Vec<_>>().join("\n");
    let n = lines.chars().count();
    if n > MAX_CHARS { lines.chars().skip(n - MAX_CHARS).collect() } else { lines }
}

pub fn summary_request(s: &AiSettings, entries: &[Value]) -> Value {
    json!({
        "model": s.main_model,
        "max_tokens": SUMMARY_MAX_TOKENS,
        "output_config": {"effort": "low"},
        "messages": [{"role": "user", "content": summary_prompt(&s.person_name, &s.helper_name, &summary_lines(entries))}],
    })
}

pub fn weekly_summary_with(client: Option<&ClaudeClient>, s: &AiSettings, entries: &[Value]) -> Result<String> {
    if entries.is_empty() {
        return Ok(format!("{} didn't use the helper this week.", s.person_name));
    }
    let client = client.ok_or_else(|| anyhow!("not paired"))?;
    let msg = client.create_blocking(summary_request(s, entries))?;
    Ok(text_of(&msg))
}

/// Blocking. The caller sends it with `notify("Weekly helper summary for {person}", text, kind="summary")`.
pub fn weekly_summary(cfg: &crate::config::Config, entries: &[Value]) -> Result<String> {
    let s = AiSettings::from_config(cfg);
    let client = WorkerAuth::current().map(|a| ClaudeClient::new(&a));
    weekly_summary_with(client.as_ref(), &s, entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_shape() {
        let s = AiSettings { person_name: "Nana".into(), helper_name: "Sam".into(), ..Default::default() };
        assert_eq!(weekly_summary_with(None, &s, &[]).unwrap(), "Nana didn't use the helper this week.");
        let b = summary_request(&s, &[json!({"kind": "question", "text": "你好"})]);
        assert_eq!(b["model"], "claude-haiku-5-5");
        assert_eq!(b["max_tokens"], 4000);
        let text = b["messages"][0]["content"].as_str().unwrap();
        assert!(text.starts_with("Here is a week of activity from Nana's computer helper. Write a short summary for Sam:"));
        assert!(text.ends_with("under 200 words.\n\n{\"kind\":\"question\",\"text\":\"你好\"}"));
        let big: Vec<Value> = (0..5000).map(|i| json!({"i": i, "pad": "x".repeat(20)})).collect();
        assert_eq!(summary_lines(&big).chars().count(), MAX_CHARS);
    }
}
