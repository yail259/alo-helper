//! Everything the ai area reads from other areas, in one place:
//! - `AiSettings`: the config values this area uses, read from `crate::config::Config::to_json()` so the
//!   area does not depend on Config's exact field types.
//! - `Notebook`: the logbook calls used here (implemented for `crate::logbook::Logbook`, plus an in-memory
//!   one for tests).
//! - `WorkerAuth`: the server URL and device token, from `crate::remote::Remote`.
use chrono::{DateTime, Duration as ChronoDuration, Local};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct AiSettings {
    pub person_name: String,
    pub helper_name: String,
    pub main_model: String,
    pub expert_model: String,
    pub watch_model: String,
    pub effort: String,
    pub scan_enabled: bool,
    pub scan_interval_seconds: u64,
    pub ask_before_acting: bool,
    pub voice_yes_for_low_risk: bool,
    pub share_questions: bool,
    pub language: String,
    pub max_steps_per_question: u32,
    pub weekly_summary: bool,
    pub scam_cover: bool,
    pub server_url: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            person_name: "Grandma".into(),
            helper_name: "your helper".into(),
            main_model: "claude-haiku-5-5".into(),
            expert_model: "claude-opus-5-5".into(),
            watch_model: "typesafe/jev-1.14".into(),
            effort: "low".into(),
            scan_enabled: true,
            scan_interval_seconds: 60,
            ask_before_acting: true,
            voice_yes_for_low_risk: true,
            share_questions: true,
            language: "en".into(),
            max_steps_per_question: 30,
            weekly_summary: true,
            scam_cover: true,
            server_url: String::new(),
        }
    }
}

fn get_str(v: &Value, k: &str, d: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => d.to_owned(),
    }
}

fn get_bool(v: &Value, k: &str, d: bool) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(d),
        Some(Value::String(s)) => match s.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => true,
            "false" | "0" | "no" | "off" => false,
            _ => d,
        },
        _ => d,
    }
}

fn get_u64(v: &Value, k: &str, d: u64) -> u64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_f64().map(|f| f.max(0.0) as u64).unwrap_or(d),
        Some(Value::String(s)) => s.trim().parse::<f64>().map(|f| f.max(0.0) as u64).unwrap_or(d),
        _ => d,
    }
}

impl AiSettings {
    /// From the config's JSON form (the same keys as config.json); missing keys get the defaults.
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        Self {
            person_name: get_str(v, "person_name", &d.person_name),
            helper_name: get_str(v, "helper_name", &d.helper_name),
            main_model: get_str(v, "main_model", &d.main_model),
            expert_model: get_str(v, "expert_model", &d.expert_model),
            watch_model: get_str(v, "watch_model", &d.watch_model),
            effort: get_str(v, "effort", &d.effort),
            scan_enabled: get_bool(v, "scan_enabled", d.scan_enabled),
            // the server clamps to 20..3600; clamp here too so a bad value can't spin the scanner
            scan_interval_seconds: get_u64(v, "scan_interval_seconds", d.scan_interval_seconds).clamp(20, 3600),
            ask_before_acting: get_bool(v, "ask_before_acting", d.ask_before_acting),
            voice_yes_for_low_risk: get_bool(v, "voice_yes_for_low_risk", d.voice_yes_for_low_risk),
            share_questions: get_bool(v, "share_questions", d.share_questions),
            language: get_str(v, "language", &d.language),
            max_steps_per_question: get_u64(v, "max_steps_per_question", 30).clamp(1, 200) as u32,
            weekly_summary: get_bool(v, "weekly_summary", d.weekly_summary),
            scam_cover: get_bool(v, "scam_cover", d.scam_cover),
            server_url: get_str(v, "server_url", "").trim_end_matches('/').to_owned(),
        }
    }

    pub fn from_config(c: &crate::config::Config) -> Self {
        Self::from_json(&c.to_json())
    }
}

/// The logbook calls this area makes. `Logbook` implements it; tests use `MemoryNotebook`.
pub trait Notebook: Send + Sync {
    fn add(&self, kind: &str, data: Value);
    fn entries_since(&self, since: DateTime<Local>) -> Vec<Value>;
    fn get_state(&self, key: &str) -> Option<Value>;
    fn set_state(&self, key: &str, value: Value);
}

impl Notebook for crate::logbook::Logbook {
    fn add(&self, kind: &str, data: Value) {
        crate::logbook::Logbook::add(self, kind, data)
    }
    fn entries_since(&self, since: DateTime<Local>) -> Vec<Value> {
        crate::logbook::Logbook::entries(self, since)
    }
    fn get_state(&self, key: &str) -> Option<Value> {
        crate::logbook::Logbook::get_state(self, key)
    }
    fn set_state(&self, key: &str, value: Value) {
        crate::logbook::Logbook::set_state(self, key, value)
    }
}

/// Last `n` entries of `kind` in the last `within_minutes` (Python `recent` / `recent_questions`).
pub fn recent(nb: &dyn Notebook, kind: &str, n: usize, within_minutes: i64) -> Vec<Value> {
    let since = Local::now() - ChronoDuration::minutes(within_minutes);
    let all: Vec<Value> = nb
        .entries_since(since)
        .into_iter()
        .filter(|e| e.get("kind").and_then(Value::as_str) == Some(kind))
        .collect();
    let skip = all.len().saturating_sub(n);
    all.into_iter().skip(skip).collect()
}

/// In-memory notebook (tests, and a stand-in when no logbook is available).
#[derive(Default)]
pub struct MemoryNotebook {
    entries: Mutex<Vec<Value>>,
    state: Mutex<HashMap<String, Value>>,
}

impl MemoryNotebook {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn all(&self) -> Vec<Value> {
        self.entries.lock().clone()
    }
}

impl Notebook for MemoryNotebook {
    fn add(&self, kind: &str, data: Value) {
        let mut m = Map::new();
        m.insert("time".into(), json!(Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()));
        m.insert("kind".into(), json!(kind));
        if let Value::Object(o) = data {
            m.extend(o);
        }
        self.entries.lock().push(Value::Object(m));
    }
    fn entries_since(&self, since: DateTime<Local>) -> Vec<Value> {
        let cutoff = since.format("%Y-%m-%dT%H:%M:%S").to_string();
        self.entries
            .lock()
            .iter()
            .filter(|e| e.get("time").and_then(Value::as_str).map(|t| t >= cutoff.as_str()).unwrap_or(true))
            .cloned()
            .collect()
    }
    fn get_state(&self, key: &str) -> Option<Value> {
        self.state.lock().get(key).cloned()
    }
    fn set_state(&self, key: &str, value: Value) {
        self.state.lock().insert(key.to_owned(), value);
    }
}

/// Where the worker is and the device token. Never printed: Debug hides the token.
#[derive(Clone)]
pub struct WorkerAuth {
    pub server_url: String,
    token: String,
}

impl std::fmt::Debug for WorkerAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerAuth").field("server_url", &self.server_url).field("token", &"<hidden>").finish()
    }
}

impl WorkerAuth {
    pub fn new(server_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self { server_url: server_url.into().trim_end_matches('/').to_owned(), token: token.into() }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// The paired device's server and token, if paired.
    pub fn current() -> Option<Self> {
        let remote = crate::remote::Remote::current()?;
        let token = remote.token();
        if token.is_empty() {
            return None;
        }
        Some(Self::new(crate::remote::Remote::server_url(), token))
    }
}

/// The server URL even when not paired (offline checks need it).
pub fn server_url() -> String {
    crate::remote::Remote::server_url()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_json_with_defaults() {
        let s = AiSettings::from_json(&json!({"person_name": "Nana", "scan_interval_seconds": 5,
            "ask_before_acting": false, "server_url": "https://x.dev/"}));
        assert_eq!(s.person_name, "Nana");
        assert_eq!(s.helper_name, "your helper");
        assert_eq!(s.scan_interval_seconds, 20);
        assert!(!s.ask_before_acting);
        assert_eq!(s.server_url, "https://x.dev");
        assert_eq!(s.max_steps_per_question, 30);
    }

    #[test]
    fn recent_takes_the_last_n_of_a_kind() {
        let nb = MemoryNotebook::new();
        for i in 0..5 {
            nb.add("question_done", json!({"text": format!("q{i}"), "answer": "a"}));
            nb.add("other", json!({}));
        }
        let r = recent(&nb, "question_done", 3, 15);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0]["text"], "q2");
        assert_eq!(r[2]["text"], "q4");
    }

    #[test]
    fn auth_debug_hides_the_token() {
        let a = WorkerAuth::new("https://x", "secret-token");
        assert!(!format!("{a:?}").contains("secret"));
    }
}
