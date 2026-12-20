//! system area: the activity logbook (port of helper/logbook.py; controller.md §12). SAME on-disk
//! format as the Python app so her history carries over:
//! - `activity.log`: one entry per line, `base64(DPAPI(utf8(JSON)))`, ASCII. JSON =
//!   `{"time": "YYYY-MM-DDTHH:MM:SS" (local), "kind": ..., ...data}`.
//! - `state.json`: a plain JSON object; Alo's notes about her computer inside it are sealed like the log
//!   (`"enc:" + base64(DPAPI(JSON))` on Windows).
//!
//! `Logbook` is Send + Sync: the activity file and state.json each have their own lock.
//! Fixes: state.json is written atomically and a damaged state.json reads as empty (a copy is kept as
//! `state.json.bad`) instead of raising (bug 6).

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use chrono::{DateTime, Duration, Local, NaiveDateTime};
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// state.json keys kept sealed: what Alo has learned about her computer.
const SEALED_STATE: &[&str] = &["notes"];

pub struct Logbook {
    path: PathBuf,
    state_path: PathBuf,
    lock: Mutex<()>,
    state_lock: Mutex<()>,
}

/// Parse a logbook time (`2026-12-14T01:01:28`, fractions and offsets tolerated) as local naive time.
pub fn parse_time(s: &str) -> Option<NaiveDateTime> {
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some(t);
        }
    }
    DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Local).naive_local())
}

fn now_iso() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Seal one entry into a logbook line.
pub fn seal(entry: &Value) -> anyhow::Result<String> {
    let json = serde_json::to_vec(entry)?;
    Ok(B64.encode(crate::win::dpapi::protect(&json)?))
}

/// Open one logbook line (None if damaged).
pub fn open_line(line: &str) -> Option<Value> {
    let bytes = B64.decode(line.trim()).ok()?;
    let plain = crate::win::dpapi::unprotect(&bytes).ok()?;
    let v: Value = serde_json::from_slice(&plain).ok()?;
    v.is_object().then_some(v)
}

fn entry_time(e: &Value) -> Option<NaiveDateTime> {
    e.get("time").and_then(Value::as_str).and_then(parse_time)
}

impl Logbook {
    /// The logbook in `%APPDATA%\Alo`.
    pub fn open() -> Self {
        Self::open_in(&crate::paths::data_dir())
    }

    /// The logbook in a chosen folder (tests).
    pub fn open_in(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        Logbook {
            path: dir.join("activity.log"),
            state_path: dir.join("state.json"),
            lock: Mutex::new(()),
            state_lock: Mutex::new(()),
        }
    }

    /// Append `{"time", "kind", ...data}`. `data` should be an object; anything else is stored under
    /// `"value"`. Failures are logged, never raised.
    pub fn add(&self, kind: &str, data: Value) {
        let mut entry = Map::new();
        entry.insert("time".into(), Value::String(now_iso()));
        entry.insert("kind".into(), Value::String(kind.to_owned()));
        match data {
            Value::Object(m) => {
                for (k, v) in m {
                    if k != "time" && k != "kind" {
                        entry.insert(k, v);
                    }
                }
            }
            Value::Null => {}
            other => {
                entry.insert("value".into(), other);
            }
        }
        self.add_entry(Value::Object(entry));
    }

    fn add_entry(&self, entry: Value) {
        let line = match seal(&entry) {
            Ok(l) => l,
            Err(e) => {
                log::warn!("logbook entry not written: {e}");
                return;
            }
        };
        let _g = self.lock.lock();
        let r = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
        if let Err(e) = r {
            log::warn!("logbook entry not written: {e}");
        }
    }

    fn lines(&self) -> Vec<String> {
        let _g = self.lock.lock();
        std::fs::read_to_string(&self.path)
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// Every readable entry, oldest first (damaged lines skipped).
    pub fn all_entries(&self) -> Vec<Value> {
        self.lines().iter().filter(|l| !l.trim().is_empty()).filter_map(|l| open_line(l)).collect()
    }

    /// Entries with `time >= since`.
    pub fn entries(&self, since: DateTime<Local>) -> Vec<Value> {
        let since = since.naive_local();
        self.all_entries().into_iter().filter(|e| entry_time(e).map(|t| t >= since).unwrap_or(false)).collect()
    }

    /// The last `n` entries of `kind` within the last `within_minutes`.
    pub fn recent(&self, kind: &str, n: usize, within_minutes: i64) -> Vec<Value> {
        let all: Vec<Value> = self
            .entries(Local::now() - Duration::minutes(within_minutes))
            .into_iter()
            .filter(|e| e.get("kind").and_then(Value::as_str) == Some(kind))
            .collect();
        let skip = all.len().saturating_sub(n);
        all.into_iter().skip(skip).collect()
    }

    /// The last `n` `question_done` entries within the last `within_minutes` (Python default 3, 15).
    pub fn recent_questions(&self, n: usize, within_minutes: i64) -> Vec<Value> {
        self.recent("question_done", n, within_minutes)
    }

    /// Drop entries older than `keep_days` and damaged lines; returns how many went.
    pub fn prune(&self, keep_days: u32) -> usize {
        let cutoff = Local::now().naive_local() - Duration::days(keep_days as i64);
        let _g = self.lock.lock();
        let Ok(text) = std::fs::read_to_string(&self.path) else { return 0 };
        let lines: Vec<&str> = text.lines().collect();
        let keep: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| open_line(l).and_then(|e| entry_time(&e)).map(|t| t >= cutoff).unwrap_or(false))
            .collect();
        if keep.len() != lines.len() {
            let tmp = self.path.with_extension("tmp");
            let body: String = keep.iter().map(|l| format!("{l}\n")).collect();
            if std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &self.path)).is_err() {
                log::warn!("couldn't prune the logbook");
                return 0;
            }
        }
        lines.len() - keep.len()
    }

    // --- small unencrypted state ---

    fn read_state(&self) -> Map<String, Value> {
        let Ok(text) = std::fs::read_to_string(&self.state_path) else { return Map::new() };
        match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(m)) => m,
            _ => {
                if !text.trim().is_empty() {
                    log::warn!("state.json is damaged; starting it again");
                    let mut bad = self.state_path.as_os_str().to_owned();
                    bad.push(".bad");
                    let _ = std::fs::write(PathBuf::from(bad), &text);
                }
                Map::new()
            }
        }
    }

    pub fn get_state(&self, k: &str) -> Option<Value> {
        let _g = self.state_lock.lock();
        let v = self.read_state().remove(k)?;
        match v.as_str().and_then(|s| s.strip_prefix("enc:")) {
            Some(sealed) => open_line(sealed).and_then(|mut o| o.get_mut("v").map(Value::take)),
            None => Some(v),
        }
    }

    pub fn set_state(&self, k: &str, v: Value) {
        let v = if SEALED_STATE.contains(&k) && cfg!(windows) {
            match seal(&serde_json::json!({ "v": v })) {
                Ok(s) => Value::String(format!("enc:{s}")),
                Err(e) => {
                    log::warn!("couldn't seal {k}: {e}");
                    return;
                }
            }
        } else {
            v
        };
        let _g = self.state_lock.lock();
        let mut state = self.read_state();
        state.insert(k.to_owned(), v);
        let tmp = self.state_path.with_extension("json.tmp");
        let text = serde_json::to_string(&Value::Object(state)).unwrap_or_else(|_| "{}".into());
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.state_path)) {
            log::warn!("couldn't save state.json: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alo-logbook-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn round_trip_and_filters() {
        assert_send_sync::<Logbook>();
        let d = temp_dir("rt");
        let lb = Logbook::open_in(&d);
        lb.add("question", json!({"text": "怎么把字变大？"}));
        lb.add("question_done", json!({"text": "q1", "answer": "a1"}));
        lb.add("question_done", json!({"text": "q2", "answer": "a2"}));
        lb.add("wake_word", json!({"with_question": true}));
        let all = lb.entries(Local::now() - Duration::minutes(1));
        assert_eq!(all.len(), 4);
        assert_eq!(all[0]["kind"], "question");
        assert_eq!(all[0]["text"], "怎么把字变大？");
        assert!(parse_time(all[0]["time"].as_str().unwrap()).is_some());
        assert_eq!(lb.entries(Local::now() + Duration::minutes(1)).len(), 0);
        let rq = lb.recent_questions(1, 15);
        assert_eq!(rq.len(), 1);
        assert_eq!(rq[0]["text"], "q2");
        // every line is ASCII base64
        let text = std::fs::read_to_string(d.join("activity.log")).unwrap();
        assert!(text.lines().all(|l| l.is_ascii() && B64.decode(l).is_ok()));
    }

    #[test]
    fn prune_drops_old_and_damaged() {
        let d = temp_dir("prune");
        let lb = Logbook::open_in(&d);
        let old = json!({"time": "2020-01-01T10:00:00", "kind": "question", "text": "old"});
        let mut body = seal(&old).unwrap() + "\n" + "garbage-line\n";
        body += &(seal(&json!({"time": now_iso(), "kind": "scan", "first": 0.1})).unwrap() + "\n");
        std::fs::write(d.join("activity.log"), body).unwrap();
        assert_eq!(lb.all_entries().len(), 2);
        assert_eq!(lb.prune(90), 2);
        assert_eq!(lb.all_entries().len(), 1);
        assert_eq!(lb.prune(90), 0);
    }

    #[test]
    fn state_round_trip_and_damage() {
        let d = temp_dir("state");
        let lb = Logbook::open_in(&d);
        assert_eq!(lb.get_state("alo_spot"), None);
        lb.set_state("alo_spot", json!({"x": 10, "y": 20}));
        lb.set_state("last_summary", json!("2026-12-14T01:00:00"));
        assert_eq!(lb.get_state("alo_spot"), Some(json!({"x": 10, "y": 20})));
        std::fs::write(d.join("state.json"), "{\"notes\": [").unwrap();
        assert_eq!(lb.get_state("notes"), None);
        assert!(d.join("state.json.bad").exists());
        lb.set_state("notes", json!(["printer is HP"]));
        assert_eq!(lb.get_state("notes"), Some(json!(["printer is HP"])));
        let raw = std::fs::read_to_string(&lb.state_path).unwrap();
        assert_eq!(raw.contains("printer"), !cfg!(windows), "notes are sealed on disk on Windows");
    }

    /// Her real Python logbook decrypts (read only; prints only a count).
    #[test]
    fn python_logbook_reads() {
        let Some(appdata) = std::env::var_os("APPDATA") else { return };
        let dir = Path::new(&appdata).join("Alo");
        let Ok(text) = std::fs::read_to_string(dir.join("activity.log")) else { return };
        let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
        let ok = text.lines().filter_map(open_line).filter(|e| entry_time(e).is_some()).count();
        eprintln!("python logbook: {ok}/{lines} entries readable");
        assert!(lines == 0 || ok * 10 >= lines * 9);
    }
}
