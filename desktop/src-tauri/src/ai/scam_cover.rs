//! The full-screen cover's words and "Close this page for me" (spec/ai.md §6). The cover window itself
//! is a Svelte window owned by the UI/core areas.
use super::cancel::Cancel;
use regex::Regex;
use std::sync::LazyLock;
use std::time::Duration;

pub const COVER_RGB: (u8, u8, u8) = (140, 52, 33);
pub const COVER_ALPHA: u8 = 235;

static BROWSER_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(Google Chrome|Edge|Firefox|Opera|Brave|Vivaldi|Internet Explorer)\s*$").unwrap()
});

/// The cover's strings; unknown lang falls back to en. `{helper}` is filled.
pub fn cover_text(key: &str, lang: &str, helper: &str) -> String {
    let en = |k: &str| -> &'static str {
        match k {
            "headline" => "This is a fake warning. Your computer is fine.",
            "line" => "Don't call any number on it, and don't let anyone into your computer.",
            "close" => "Close this page for me",
            "call" => "Call {helper}",
            "dismiss" => "It's fine, show me the screen",
            _ => "",
        }
    };
    let zh = |k: &str| -> &'static str {
        match k {
            "headline" => "这是假的警告，您的电脑没事。",
            "line" => "上面的电话一个都别打，也别让任何人远程进您的电脑。",
            "close" => "帮我关掉这个网页",
            "call" => "给{helper}打电话",
            "dismiss" => "没事，让我看看屏幕",
            _ => "",
        }
    };
    let text = if lang == "zh" { zh(key) } else { en(key) };
    let text = if text.is_empty() { en(key) } else { text };
    text.replace("{helper}", helper)
}

pub fn is_browser_title(title: &str) -> bool {
    BROWSER_TITLE.is_match(title)
}

/// Blocking; run after the cover is hidden. Esc twice (leave full screen), then Ctrl+W, but only if a
/// browser is in front (never close her work, never kill the browser).
pub fn close_scam_page() -> bool {
    let c = Cancel::new();
    let settle = Duration::from_millis(400);
    std::thread::sleep(settle);
    for _ in 0..2 {
        if let Err(e) = super::actions::press_keys_simple(&["esc"], &c) {
            log::warn!("close_scam_page: {e}");
            return false;
        }
    }
    std::thread::sleep(settle);
    let title = super::winutil::foreground_window_title();
    if !is_browser_title(&title) {
        log::info!("close_scam_page: front window {} isn't a browser; not sending Ctrl+W", super::prompts::py_repr(&title));
        return false;
    }
    match super::actions::press_keys_simple(&[super::actions::SHORTCUT_KEY, "w"], &c) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("close_scam_page: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_words_and_browser_titles() {
        assert_eq!(cover_text("call", "en", "Sam"), "Call Sam");
        assert_eq!(cover_text("call", "zh", "小明"), "给小明打电话");
        assert_eq!(cover_text("close", "fr", "x"), "Close this page for me");
        assert!(is_browser_title("VIRUS ALERT - Microsoft Edge"));
        assert!(is_browser_title("Support - Google Chrome "));
        assert!(!is_browser_title("Document1 - Word"));
        assert!(!is_browser_title(""));
    }
}
