//! No internet: detection and the answers for it (spec/ai.md §8).
use regex::Regex;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::LazyLock;
use std::time::Duration;

pub const DEFAULT_HOST: &str = "alo.blueprintlab.workers.dev";
const NO_WINDOW: u32 = 0x0800_0000;

fn host_of(server_url: &str) -> String {
    url::Url::parse(server_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| DEFAULT_HOST.to_owned())
}

/// TCP connect to the server's host on 443 with a 3 s timeout (blocking).
pub fn online(server_url: &str) -> bool {
    let host = host_of(server_url);
    let Ok(addrs) = (host.as_str(), 443).to_socket_addrs() else { return false };
    addrs.into_iter().any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
}

#[cfg(windows)]
fn decode(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, w: *mut u16, wn: i32) -> i32;
    }
    const MB_ERR_INVALID_CHARS: u32 = 0x8;
    // mbcs (the ANSI code page, CP_ACP = 0), then gbk (936)
    for cp in [0u32, 936] {
        let n = unsafe {
            MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut(), 0)
        };
        if n > 0 {
            let mut buf = vec![0u16; n as usize];
            let m = unsafe {
                MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, bytes.as_ptr(), bytes.len() as i32, buf.as_mut_ptr(), n)
            };
            if m > 0 {
                return String::from_utf16_lossy(&buf[..m as usize]);
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(not(windows))]
fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Run `netsh <args>` (no console window, 10 s timeout); "" on any failure.
fn netsh(args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("netsh");
    cmd.args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = NO_WINDOW;
    let Ok(child) = cmd.stdout(std::process::Stdio::piped()).spawn() else { return String::new() };
    let (tx, rx) = std::sync::mpsc::channel();
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(out)) => decode(&out.stdout),
        Ok(Err(_)) => String::new(),
        Err(_) => {
            log::info!("netsh timed out (pid {pid})");
            String::new()
        }
    }
}

static NO_WIFI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)no wireless interface|没有无线接口").unwrap());
static WIFI_OFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Software Off|Hardware Off|软件\s*关|硬件\s*关").unwrap());
static STATE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:State|状态)\s*:\s*(.+)$").unwrap());
static PROFILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)(?:All User Profile|所有用户配置文件)\s*:\s*(.+)$").unwrap());

/// "none" | "off" | "connected" | "disconnected" | "unknown" from `netsh wlan show interfaces`.
pub fn wifi_state(text: &str) -> &'static str {
    if text.trim().is_empty() || NO_WIFI.is_match(text) {
        return "none";
    }
    if WIFI_OFF.is_match(text) {
        return "off";
    }
    let Some(c) = STATE_LINE.captures(text) else { return "unknown" };
    let v = c[1].trim().to_lowercase();
    if v == "connected" || v == "已连接" {
        "connected"
    } else if v.contains("disconnect") || v.contains("断开") {
        "disconnected"
    } else {
        "unknown"
    }
}

/// Saved Wi-Fi profiles in netsh's listing order.
pub fn known_networks(text: &str) -> Vec<String> {
    PROFILE.captures_iter(text).map(|c| c[1].trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

/// "back" | "wifi_off" | "not_connected" | "no_internet" | "cable" (blocking; may try saved networks).
pub fn diagnose(server_url: &str) -> &'static str {
    diagnose_with(server_url, true, &|| false)
}

/// `diagnose`, stopping early when `stop()` turns true (the Python version could block over a minute).
pub fn diagnose_with(server_url: &str, reconnect: bool, stop: &dyn Fn() -> bool) -> &'static str {
    let mut state = wifi_state(&netsh(&["wlan", "show", "interfaces"]));
    log::info!("offline: wifi is {state}");
    if state == "disconnected" && reconnect {
        'outer: for name in known_networks(&netsh(&["wlan", "show", "profiles"])).into_iter().take(3) {
            log::info!("offline: trying a saved Wi-Fi network");
            let arg = format!("name={name}");
            netsh(&["wlan", "connect", &arg]);
            for _ in 0..8 {
                std::thread::sleep(Duration::from_secs(1));
                if stop() {
                    break 'outer;
                }
                if online(server_url) {
                    return "back";
                }
            }
        }
        state = wifi_state(&netsh(&["wlan", "show", "interfaces"]));
    }
    if online(server_url) {
        return "back";
    }
    problem_for(state)
}

fn problem_for(state: &str) -> &'static str {
    match state {
        "off" => "wifi_off",
        "disconnected" => "not_connected",
        "connected" => "no_internet",
        "none" => "cable",
        _ => "no_internet",
    }
}

/// The spoken answer for a question asked while offline: `offline_back` or `offline_<problem>`.
pub fn offline_answer(_question: &str) -> Option<String> {
    let problem = diagnose(&super::settings::server_url());
    Some(crate::words::t(&format!("offline_{problem}")))
}

/// Wait (blocking) until the server is reachable again, checking every 10 s; gives up after an hour
/// or when `stop()` is true. Returns how long it was down.
pub fn wait_for_internet(server_url: &str, stop: &dyn Fn() -> bool) -> Option<Duration> {
    let since = std::time::Instant::now();
    while !online(server_url) {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_secs(1));
            if stop() {
                return None;
            }
        }
        if since.elapsed() > Duration::from_secs(3600) {
            return None;
        }
    }
    Some(since.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_states_in_english_and_chinese() {
        assert_eq!(wifi_state(""), "none");
        assert_eq!(wifi_state("There is no wireless interface on the system."), "none");
        assert_eq!(wifi_state("    Radio status : Hardware On\n Software Off\n"), "off");
        assert_eq!(wifi_state("    Name : Wi-Fi\n    State                  : connected\n"), "connected");
        assert_eq!(wifi_state("    State : disconnected\n"), "disconnected");
        assert_eq!(wifi_state("    状态                   : 已连接\n"), "connected");
        assert_eq!(wifi_state("    状态 : 已断开连接\n"), "disconnected");
        assert_eq!(wifi_state("    State : associating\n"), "unknown");
        assert_eq!(wifi_state("Name : Wi-Fi\n"), "unknown");
    }

    #[test]
    fn saved_networks_in_order() {
        let t = "User profiles\n-------------\n    All User Profile     : Home 5G\r\n    All User Profile     : Cafe\n    所有用户配置文件 : 家\n";
        assert_eq!(known_networks(t), ["Home 5G", "Cafe", "家"]);
    }

    #[test]
    fn problems_and_hosts() {
        assert_eq!(problem_for("off"), "wifi_off");
        assert_eq!(problem_for("none"), "cable");
        assert_eq!(problem_for("unknown"), "no_internet");
        assert_eq!(host_of("https://alo.example.dev/x"), "alo.example.dev");
        assert_eq!(host_of(""), DEFAULT_HOST);
    }
}
