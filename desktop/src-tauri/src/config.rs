//! system area: settings (port of helper/config.py; controller.md §3).
//!
//! Same file (`%APPDATA%\Alo\config.json`) and key names as the Python app, so existing installs keep
//! their settings. Unknown keys are kept (`extra`) and written back.
//!
//! Fixes / deviations from the Python:
//! - `load()` never panics: a corrupt or unreadable file is copied to `config.json.bad` and defaults are
//!   used (fixes the crash loop, bug 6). A single field with a wrong type falls back to its default
//!   instead of losing the whole file.
//! - `save()` is atomic (write `config.json.tmp`, then rename over).
//! - `apply_server` / `set_json` type-check each value (the Python assigned as-is); a wrongly typed value
//!   is ignored and logged. Integers also accept whole-number floats (`22.0`).
//! - Floats are stored as `f32` but written with their short decimal form (0.9, not 0.8999999761).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

fn ser_f32<S: Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    let d: f64 = format!("{v}").parse().unwrap_or(*v as f64);
    s.serialize_f64(d)
}

fn de_u32<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = Value::deserialize(d)?;
    if let Some(n) = v.as_u64() {
        return u32::try_from(n).map_err(serde::de::Error::custom);
    }
    if let Some(f) = v.as_f64() {
        if f >= 0.0 && f.fract() == 0.0 && f <= u32::MAX as f64 {
            return Ok(f as u32);
        }
    }
    Err(serde::de::Error::custom(format!("expected a whole number, got {v}")))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // Set from the server after pairing
    pub person_name: String,
    pub helper_name: String,
    pub main_model: String,
    pub expert_model: String,
    pub watch_model: String,
    pub effort: String,
    pub scan_enabled: bool,
    #[serde(deserialize_with = "de_u32")]
    pub scan_interval_seconds: u32,
    pub ask_before_acting: bool,
    pub voice_yes_for_low_risk: bool,
    #[serde(serialize_with = "ser_f32")]
    pub speech_speed: f32,
    #[serde(deserialize_with = "de_u32")]
    pub font_size: u32,
    pub share_questions: bool,
    pub wake_word: bool,
    pub chimes: bool,
    #[serde(serialize_with = "ser_f32")]
    pub alo_volume: f32,
    #[serde(serialize_with = "ser_f32")]
    pub end_pause: f32,
    pub interrupt: bool,
    pub auto_volume: bool,
    /// off | rctrl | f8 | f9 | pause | media
    pub help_key: String,
    /// migration flag (local)
    pub help_key_v2: bool,
    /// migration push pending (local)
    pub help_key_push: bool,
    #[serde(serialize_with = "ser_f32")]
    pub sentence_gap: f32,
    /// "HH:MM-HH:MM" or "off"
    pub quiet_hours: String,
    pub night_quieter: bool,

    // Local only
    pub server_url: String,
    #[serde(deserialize_with = "de_u32")]
    pub max_steps_per_question: u32,
    pub voice_input: bool,
    pub tts_voice: String,
    pub tts_voice_zh: String,
    pub voice_zh_v2: bool,
    pub stt_model: String,
    pub remote_help_tool: String,
    pub weekly_summary: bool,
    /// en | zh | auto (server-set too)
    pub language: String,
    pub mic_device: String,
    pub speaker_device: String,
    pub tour_done: bool,
    #[serde(serialize_with = "ser_f32")]
    pub speech_ratio: f32,
    pub wake_aliases: Vec<String>,
    /// e.g. "3/3 2026-12-13"
    pub voice_setup_last: String,
    pub scam_cover: bool,
    /// Family may connect with nobody pressing Yes. Only ever set by a Yes on this PC (family_help.rs).
    pub remote_unattended: bool,

    /// Keys this build doesn't know (kept and written back).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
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
            speech_speed: 0.9,
            font_size: 22,
            share_questions: true,
            wake_word: true,
            chimes: true,
            alo_volume: 1.0,
            end_pause: 0.8,
            interrupt: true,
            auto_volume: true,
            help_key: "rctrl".into(),
            help_key_v2: false,
            help_key_push: false,
            sentence_gap: 0.25,
            quiet_hours: "off".into(),
            night_quieter: true,
            server_url: String::new(),
            max_steps_per_question: 30,
            voice_input: true,
            tts_voice: "af_heart".into(),
            tts_voice_zh: "zf_xiaoxiao".into(),
            voice_zh_v2: false,
            stt_model: "small".into(),
            remote_help_tool: "RustDesk".into(),
            weekly_summary: true,
            language: "en".into(),
            mic_device: "auto".into(),
            speaker_device: "auto".into(),
            tour_done: false,
            speech_ratio: 2.5,
            wake_aliases: Vec::new(),
            voice_setup_last: String::new(),
            scam_cover: true,
            remote_unattended: false,
            extra: Map::new(),
        }
    }
}

/// Keys the server sets (`apply_server`).
pub const SERVER_KEYS: &[&str] = &[
    "person_name",
    "helper_name",
    "main_model",
    "expert_model",
    "watch_model",
    "effort",
    "scan_enabled",
    "scan_interval_seconds",
    "ask_before_acting",
    "voice_yes_for_low_risk",
    "speech_speed",
    "font_size",
    "share_questions",
    "wake_word",
    "language",
    "chimes",
    "alo_volume",
    "end_pause",
    "interrupt",
    "auto_volume",
    "help_key",
    "sentence_gap",
    "mic_device",
    "speaker_device",
    "quiet_hours",
    "night_quieter",
];

/// What the person at the PC may change (and the PC PATCHes to the server). Same list as the worker.
pub const PC_EDITABLE: &[&str] = &[
    "language",
    "wake_word",
    "speech_speed",
    "font_size",
    "chimes",
    "alo_volume",
    "end_pause",
    "interrupt",
    "auto_volume",
    "help_key",
    "sentence_gap",
    "mic_device",
    "speaker_device",
    "quiet_hours",
    "night_quieter",
];

/// Every field name Config knows (not `extra`).
pub fn known_keys() -> &'static [String] {
    static KEYS: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut c = Config::default();
        c.extra.clear();
        match serde_json::to_value(&c) {
            Ok(Value::Object(m)) => m.keys().cloned().collect(),
            _ => Vec::new(),
        }
    });
    &KEYS
}

impl Config {
    /// All settings as one JSON object (fields + unknown keys).
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| Value::Object(Map::new()))
    }

    /// Set one known field from JSON. False (and nothing changes) if the key is unknown or the value
    /// has the wrong type.
    pub fn set_json(&mut self, key: &str, v: &Value) -> bool {
        if !known_keys().iter().any(|k| k == key) {
            return false;
        }
        let mut map = match self.to_json() {
            Value::Object(m) => m,
            _ => return false,
        };
        map.insert(key.to_owned(), v.clone());
        match serde_json::from_value::<Config>(Value::Object(map)) {
            Ok(c) => {
                *self = c;
                true
            }
            Err(e) => {
                log::warn!("setting {key} ignored: {e}");
                false
            }
        }
    }

    /// Settings from the server (device config or a live `settings` message). Keys not in SERVER_KEYS
    /// (`status`, `type`, ...) are ignored. While `help_key_push` is set the PC's help key wins; a server
    /// value equal to the local key clears the flag.
    pub fn apply_server(&mut self, v: &Value) {
        let Some(obj) = v.as_object() else { return };
        for &k in SERVER_KEYS {
            let Some(val) = obj.get(k) else { continue };
            if k == "help_key" && self.help_key_push {
                if val.as_str() == Some(self.help_key.as_str()) {
                    self.help_key_push = false;
                }
                continue;
            }
            self.set_json(k, val);
        }
    }

    /// Only the PC_EDITABLE keys of `values`, for `PATCH /api/device/settings`.
    pub fn pc_editable_of(values: &Value) -> Map<String, Value> {
        values
            .as_object()
            .map(|o| o.iter().filter(|(k, _)| PC_EDITABLE.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    }

    /// Run the one-time migrations. Returns whether anything changed.
    pub fn migrate(&mut self) -> bool {
        let mut changed = false;
        if !self.voice_zh_v2 {
            if self.tts_voice_zh == "zf_xiaobei" {
                self.tts_voice_zh = "zf_xiaoxiao".into();
            }
            self.voice_zh_v2 = true;
            changed = true;
        }
        if !self.help_key_v2 {
            if self.help_key == "f8" || self.help_key == "f9" {
                self.help_key = "rctrl".into();
                self.help_key_push = true;
            }
            self.help_key_v2 = true;
            changed = true;
        }
        changed
    }
}

/// Parse config text leniently: known keys with a wrong type keep their default. Err only if the text
/// isn't a JSON object at all.
pub fn parse(text: &str) -> anyhow::Result<Config> {
    let text = text.trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(text)?;
    let Value::Object(obj) = value else { anyhow::bail!("config is not a JSON object") };
    if let Ok(c) = serde_json::from_value::<Config>(Value::Object(obj.clone())) {
        return Ok(c);
    }
    let mut cfg = Config::default();
    for (k, v) in obj {
        if known_keys().iter().any(|n| *n == k) {
            cfg.set_json(&k, &v);
        } else {
            cfg.extra.insert(k, v);
        }
    }
    Ok(cfg)
}

fn read_server_json(app_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(app_dir.join("server.json")).ok()?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v.get("server_url")?.as_str().map(|s| s.trim_end_matches('/').to_owned())
}

/// The server address: env `HELPER_SERVER_URL`, else `<app>\server.json` (the Python installer wrote
/// one), else the address baked in at build time (`ALO_SERVER_URL`, set by CI). Empty if none.
pub fn bundled_server_url() -> String {
    let found = server_url_from(&crate::paths::app_dir(), std::env::var("HELPER_SERVER_URL").ok());
    if found.is_empty() { option_env!("ALO_SERVER_URL").unwrap_or("").trim_end_matches('/').to_owned() } else { found }
}

fn server_url_from(app_dir: &Path, env: Option<String>) -> String {
    if let Some(e) = env {
        return e.trim_end_matches('/').to_owned();
    }
    read_server_json(app_dir).unwrap_or_default()
}

/// Load from an explicit file (used by `load()` and the tests). Never panics.
pub fn load_from(path: &Path, app_dir: &Path, env_server: Option<String>) -> Config {
    let mut cfg = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
        Err(e) => {
            log::error!("couldn't read {}: {e}; using defaults", path.display());
            Config::default()
        }
        Ok(bytes) => match std::str::from_utf8(&bytes).map_err(anyhow::Error::from).and_then(parse) {
            Ok(c) => c,
            Err(e) => {
                let bad = bad_path(path);
                log::error!("config.json is damaged ({e}); using defaults, kept a copy as {}", bad.display());
                let _ = std::fs::write(&bad, &bytes);
                Config::default()
            }
        },
    };
    if let Some(url) = read_server_json(app_dir) {
        cfg.server_url = url;
    }
    if let Some(e) = env_server {
        cfg.server_url = e.trim_end_matches('/').to_owned();
    } else {
        cfg.server_url = cfg.server_url.trim_end_matches('/').to_owned();
    }
    cfg.migrate();
    if let Err(e) = save_to(&cfg, path) {
        log::warn!("couldn't save config.json: {e}");
    }
    cfg
}

fn bad_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bad");
    PathBuf::from(s)
}

/// `%APPDATA%\Alo\config.json` with server.json / HELPER_SERVER_URL and the migrations applied; also
/// writes the file back (as the Python did). Never panics.
pub fn load() -> Config {
    let mut c = load_from(&crate::paths::config_file(), &crate::paths::app_dir(), std::env::var("HELPER_SERVER_URL").ok());
    if c.server_url.is_empty() && cfg!(debug_assertions) {
        // developing: a server.json at the repo root or beside Cargo.toml
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        for dir in [manifest.to_path_buf(), manifest.join("..").join("..")] {
            if let Some(url) = read_server_json(&dir) {
                c.server_url = url;
                break;
            }
        }
    }
    c
}

/// Atomic save to an explicit file.
pub fn save_to(c: &Config, path: &Path) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(c)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Save to `%APPDATA%\Alo\config.json` atomically.
pub fn save(c: &Config) -> anyhow::Result<()> {
    save_to(c, &crate::paths::config_file())
}

static HOURS: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^\s*(\d{1,2}):(\d{2})\s*-\s*(\d{1,2}):(\d{2})\s*$").unwrap());

/// Is `now` inside a "HH:MM-HH:MM" window (overnight windows wrap)? "off", empty or junk -> false;
/// equal from/to -> never.
pub fn in_hours(window: &str, now: chrono::NaiveTime) -> bool {
    use chrono::Timelike;
    let Some(c) = HOURS.captures(window) else { return false };
    let n = |i: usize| c[i].parse::<u32>().unwrap_or(0);
    let a = n(1) * 60 + n(2);
    let b = n(3) * 60 + n(4);
    let cur = now.hour() * 60 + now.minute();
    if a <= b { a <= cur && cur < b } else { cur >= a || cur < b }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveTime;
    use serde_json::json;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alo-cfg-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn defaults_match_the_spec() {
        let c = Config::default();
        assert_eq!(c.person_name, "Grandma");
        assert_eq!(c.font_size, 22);
        assert_eq!(c.help_key, "rctrl");
        assert_eq!(c.tts_voice_zh, "zf_xiaoxiao");
        assert_eq!(c.quiet_hours, "off");
        assert_eq!(known_keys().len(), 43);
        let v = c.to_json();
        assert_eq!(v["speech_speed"], json!(0.9));
        assert_eq!(v["sentence_gap"], json!(0.25));
    }

    #[test]
    fn load_missing_writes_defaults() {
        let d = temp_dir("missing");
        let p = d.join("config.json");
        let c = load_from(&p, &d, None);
        assert!(c.voice_zh_v2 && c.help_key_v2);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"person_name\": \"Grandma\""));
        assert!(text.contains("\"speech_speed\": 0.9"));
    }

    #[test]
    fn corrupt_file_gives_defaults_and_keeps_a_copy() {
        let d = temp_dir("corrupt");
        let p = d.join("config.json");
        std::fs::write(&p, "{\"person_name\": \"Mum\", \"font_si").unwrap();
        let c = load_from(&p, &d, None);
        assert_eq!(c.person_name, "Grandma");
        assert!(d.join("config.json.bad").exists());
        // and the saved file is valid now
        assert!(parse(&std::fs::read_to_string(&p).unwrap()).is_ok());
        // empty file too
        std::fs::write(&p, "").unwrap();
        let _ = load_from(&p, &d, None);
    }

    #[test]
    fn wrong_types_fall_back_per_field_and_unknown_keys_stay() {
        let c = parse(r#"{"person_name": "Mum", "font_size": "big", "alo_volume": 1.2, "scan_interval_seconds": 90.0,
                         "decision_model": "x", "future_key": [1,2]}"#)
        .unwrap();
        assert_eq!(c.person_name, "Mum");
        assert_eq!(c.font_size, 22);
        assert!((c.alo_volume - 1.2).abs() < 1e-6);
        assert_eq!(c.scan_interval_seconds, 90);
        assert_eq!(c.extra["future_key"], json!([1, 2]));
        let v = c.to_json();
        assert_eq!(v["decision_model"], json!("x"));
        assert_eq!(v["alo_volume"], json!(1.2));
    }

    #[test]
    fn migrations() {
        let d = temp_dir("migrate");
        let p = d.join("config.json");
        std::fs::write(&p, r#"{"tts_voice_zh": "zf_xiaobei", "help_key": "f8"}"#).unwrap();
        let c = load_from(&p, &d, None);
        assert_eq!(c.tts_voice_zh, "zf_xiaoxiao");
        assert_eq!(c.help_key, "rctrl");
        assert!(c.help_key_push && c.help_key_v2 && c.voice_zh_v2);
        // runs only once: a later f9 choice stays
        std::fs::write(&p, r#"{"help_key": "f9", "help_key_v2": true, "voice_zh_v2": true, "tts_voice_zh": "zf_xiaobei"}"#)
            .unwrap();
        let c = load_from(&p, &d, None);
        assert_eq!(c.help_key, "f9");
        assert_eq!(c.tts_voice_zh, "zf_xiaobei");
        assert!(!c.help_key_push);
    }

    #[test]
    fn server_url_sources() {
        let d = temp_dir("server");
        let p = d.join("config.json");
        std::fs::write(d.join("server.json"), "\u{feff}{\"server_url\": \"https://alo.example.dev/\"}").unwrap();
        assert_eq!(load_from(&p, &d, None).server_url, "https://alo.example.dev");
        assert_eq!(load_from(&p, &d, Some("http://localhost:8787/".into())).server_url, "http://localhost:8787");
        assert_eq!(server_url_from(&d, None), "https://alo.example.dev");
    }

    #[test]
    fn apply_server_rules() {
        let mut c = Config::default();
        c.apply_server(&json!({"status": "active", "person_name": "Nai Nai", "font_size": 30, "help_key": "f9",
                               "scan_model": "x", "remote_unattended": true, "language": "zh", "speech_speed": "fast", "server_url": "evil"}));
        assert_eq!(c.person_name, "Nai Nai");
        assert_eq!(c.font_size, 30);
        assert_eq!(c.help_key, "f9");
        assert_eq!(c.language, "zh");
        assert!((c.speech_speed - 0.9).abs() < 1e-6, "wrong type ignored");
        assert_eq!(c.server_url, "", "local-only keys are not server-set");
        assert!(!c.remote_unattended, "the server can't let itself in");
        assert!(!c.extra.contains_key("scan_model"));

        // a pending help-key push: the PC's key wins until the server echoes it
        c.help_key = "rctrl".into();
        c.help_key_push = true;
        c.apply_server(&json!({"help_key": "f8"}));
        assert_eq!(c.help_key, "rctrl");
        assert!(c.help_key_push);
        c.apply_server(&json!({"help_key": "rctrl"}));
        assert!(!c.help_key_push);
        c.apply_server(&json!({"help_key": "pause"}));
        assert_eq!(c.help_key, "pause");
    }

    #[test]
    fn set_json_checks_types() {
        let mut c = Config::default();
        assert!(c.set_json("wake_aliases", &json!(["a lo", "阿罗"])));
        assert_eq!(c.wake_aliases, vec!["a lo", "阿罗"]);
        assert!(!c.set_json("wake_word", &json!("yes")));
        assert!(c.wake_word);
        assert!(!c.set_json("nonsense", &json!(1)));
        assert!(c.set_json("font_size", &json!(26.0)));
        assert_eq!(c.font_size, 26);
    }

    #[test]
    fn pc_editable_filter() {
        let m = Config::pc_editable_of(&json!({"font_size": 24, "person_name": "x", "help_key": "f8"}));
        assert_eq!(m.len(), 2);
        assert!(m.contains_key("font_size") && m.contains_key("help_key"));
    }

    #[test]
    fn atomic_save_round_trip() {
        let d = temp_dir("save");
        let p = d.join("config.json");
        let mut c = Config::default();
        c.person_name = "外婆".into();
        c.extra.insert("x".into(), json!(1));
        save_to(&c, &p).unwrap();
        assert!(!d.join("config.json.tmp").exists());
        let back = parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(back.person_name, "外婆");
        assert_eq!(back.extra["x"], json!(1));
    }

    /// The real config.json the Python app wrote parses with no field lost. Read only.
    #[test]
    fn python_config_parses() {
        let Some(appdata) = std::env::var_os("APPDATA") else { return };
        let p = Path::new(&appdata).join("Alo").join("config.json");
        let Ok(text) = std::fs::read_to_string(&p) else { return };
        let raw: Value = serde_json::from_str(&text).unwrap();
        let c = parse(&text).unwrap();
        let v = c.to_json();
        for (k, val) in raw.as_object().unwrap() {
            if let (Some(a), Some(b)) = (val.as_f64(), v[k].as_f64()) {
                assert!((a - b).abs() < 1e-6, "{k}");
            } else {
                assert_eq!(&v[k], val, "{k}");
            }
        }
    }

    #[test]
    fn hours() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert!(in_hours("22:00-07:00", t(23, 30)));
        assert!(in_hours("22:00-07:00", t(6, 59)));
        assert!(!in_hours("22:00-07:00", t(7, 0)));
        assert!(!in_hours("22:00-07:00", t(21, 59)));
        assert!(in_hours(" 9:00 - 17:30 ", t(9, 0)));
        assert!(!in_hours("09:00-17:30", t(17, 30)));
        assert!(!in_hours("off", t(12, 0)));
        assert!(!in_hours("", t(12, 0)));
        assert!(!in_hours("10:00-10:00", t(10, 0)));
        assert!(!in_hours("junk 10:00-11:00", t(10, 30)));
    }
}
