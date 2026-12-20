//! Alo's words in English and Mandarin. One table shared with the windows: `src/lib/words.json`
//! (exported from the Python app's tables). `t("greet")` reads the main table; `tn("tray.W", "ask")`
//! reads a module's table.
use parking_lot::RwLock;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static TABLES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../src/lib/words.json")).expect("words.json"));
static LANG: RwLock<&'static str> = RwLock::new("en");
static CJK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u{3400}-\u{9FFF}\u{F900}-\u{FAFF}]").unwrap());

pub fn set_language(lang: &str) {
    *LANG.write() = if lang == "zh" { "zh" } else { "en" };
}

pub fn current() -> &'static str {
    *LANG.read()
}

fn lookup(table: &str, key: &str, lang: &str) -> Option<String> {
    let t = TABLES.get(table)?;
    // the Mac has its own wording where Windows is described ("the speaker by the clock")
    let mac = cfg!(target_os = "macos").then(|| t.get(format!("{key}_mac"))).flatten();
    let entry = mac.or_else(|| t.get(key))?;
    entry.get(lang).or_else(|| entry.get("en")).and_then(Value::as_str).map(str::to_owned)
}

/// A word from the main table in the current language (the key itself if missing).
pub fn t(key: &str) -> String {
    t_in(key, current())
}

pub fn t_in(key: &str, lang: &str) -> String {
    lookup("words", key, lang).unwrap_or_else(|| key.to_owned())
}

/// A word from a module's table, e.g. `tn("tray.W", "ask")`.
pub fn tn(table: &str, key: &str) -> String {
    lookup(table, key, current()).unwrap_or_else(|| key.to_owned())
}

/// Fill `{name}` placeholders: `fill(&t("did_you_say"), &[("q", "hello")])`.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = text.to_owned();
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// `t` + `fill` in one.
pub fn tf(key: &str, values: &[(&str, &str)]) -> String {
    fill(&t(key), values)
}

/// Normalise a language setting: "zh" | "auto" | "en".
pub fn setting(value: &str) -> &'static str {
    match value.trim().to_lowercase().as_str() {
        "zh" | "zh-cn" | "chinese" | "mandarin" | "中文" | "普通话" => "zh",
        "auto" => "auto",
        _ => "en",
    }
}

pub fn has_chinese(text: &str) -> bool {
    CJK.is_match(text)
}

/// Every table, for the windows (they also import words.json directly).
pub fn all() -> &'static Value {
    &TABLES
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_in_both_languages() {
        assert_eq!(t_in("stopped", "en"), "Stopped.");
        assert_eq!(t_in("stopped", "zh"), "停下了。");
        assert_eq!(setting("中文"), "zh");
        assert!(has_chinese("阿洛 hi"));
        assert_eq!(fill("Did you say: {q}?", &[("q", "hi")]), "Did you say: hi?");
    }
}
