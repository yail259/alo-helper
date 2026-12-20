//! system area: Alo checks itself (port of helper/selftest.py; controller.md §13). No AI calls.
//! Checks in order: mic, hearing (only with a mic), speaker, sound, internet, server (no row when
//! offline but paired), voice, version. Names and sentences come from words.json's `selftest.W` table.
//!
//! Deviation: the voice area's types are not imported. The microphone is described through the small
//! `MicProbe` trait (the core can `impl selftest::MicProbe for audio::Ear`), the voice through a bool,
//! and speakers / sound / server through `Probes` (closures), so `run` is testable without hardware.
//! `run(cfg, mic, voice_ready)` fills `Probes` with the real things.

use crate::config::Config;
use serde::Serialize;
use serde_json::{Value, json};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Check {
    /// Localised check name ("Microphone" / "麦克风").
    pub name: String,
    /// Stable key ("mic", "hearing", ...).
    pub key: String,
    pub ok: bool,
    pub detail: String,
}

impl Check {
    pub fn as_tuple(&self) -> (String, bool, String) {
        (self.name.clone(), self.ok, self.detail.clone())
    }
}

/// What the self-test needs to know about the microphone.
pub trait MicProbe {
    /// The microphone in use, None if there is none.
    fn device_name(&self) -> Option<String>;
    /// The microphone sends no sound.
    fn silent(&self) -> bool;
    /// Background loudness 0..1 (the lowest channel noise floor, else the level).
    fn background(&self) -> f32;
}

/// Everything else, injectable for tests.
pub struct Probes<'a> {
    pub outputs: &'a dyn Fn() -> Vec<String>,
    pub sound_state: &'a dyn Fn() -> Option<(bool, f32)>,
    pub reachable: &'a dyn Fn(&str, u16) -> bool,
    /// None = not paired; Some(f) where f() = the server answered device_config.
    pub server_ok: Option<&'a dyn Fn() -> bool>,
    pub version: String,
}

/// A word from `selftest.W` in `lang`, with `{name}` filled.
pub fn w(key: &str, lang: &str, values: &[(&str, &str)]) -> String {
    let text = crate::words::all()
        .get("selftest.W")
        .and_then(|t| t.get(key))
        .and_then(|e| e.get(if lang == "zh" { "zh" } else { "en" }).or_else(|| e.get("en")))
        .and_then(Value::as_str)
        .unwrap_or(key)
        .to_owned();
    crate::words::fill(&text, values)
}

fn result(key: &str, ok: bool, detail: String, lang: &str) -> Check {
    Check { name: w(key, lang, &[]), key: key.to_owned(), ok, detail }
}

/// The server host from a URL ("" if none).
fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned))
}

/// TCP connect with a 3 s timeout.
pub fn reachable(host: &str, port: u16) -> bool {
    let Ok(addrs) = (host, port).to_socket_addrs() else { return false };
    addrs.into_iter().any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
}

/// The checks, with every outside thing injected.
pub fn run_with(server_url: &str, lang: &str, mic: Option<&dyn MicProbe>, voice_ready: bool, p: &Probes) -> Vec<Check> {
    let mut out = vec![];
    let mic_name = mic.and_then(|m| m.device_name());
    match (&mic, &mic_name) {
        (Some(m), Some(name)) if m.silent() => out.push(result("mic", false, w("mic_silent", lang, &[("d", name)]), lang)),
        (Some(_), Some(name)) => out.push(result("mic", true, w("mic_ok", lang, &[("d", name)]), lang)),
        _ => out.push(result("mic", false, w("mic_none", lang, &[]), lang)),
    }
    if let (Some(m), Some(_)) = (&mic, &mic_name) {
        let quiet = m.background() < 0.03;
        out.push(result("hearing", quiet, w(if quiet { "quiet_room" } else { "noisy_room" }, lang, &[]), lang));
    }
    let outputs = (p.outputs)();
    out.push(if outputs.is_empty() {
        result("speaker", false, w("spk_none", lang, &[]), lang)
    } else {
        result("speaker", true, w("spk_ok", lang, &[("n", &outputs.len().to_string())]), lang)
    });
    out.push(match (p.sound_state)() {
        None => result("sound", true, w("sound_unknown", lang, &[]), lang),
        Some((true, _)) => result("sound", false, w("sound_muted", lang, &[]), lang),
        Some((false, v)) if v < 0.15 => result("sound", false, w("sound_low", lang, &[("v", &((v * 100.0) as i32).to_string())]), lang),
        Some((false, v)) => result("sound", true, w("sound_ok", lang, &[("v", &((v * 100.0) as i32).to_string())]), lang),
    });
    let host = if server_url.is_empty() { None } else { host_of(server_url) };
    let online = match &host {
        Some(h) => (p.reachable)(h, 443),
        None => (p.reachable)("1.1.1.1", 53),
    };
    out.push(result("internet", online, w(if online { "net_ok" } else { "net_down" }, lang, &[]), lang));
    match p.server_ok {
        None => out.push(result("server", false, w("srv_unpaired", lang, &[]), lang)),
        Some(f) if online => {
            let ok = f();
            out.push(result("server", ok, w(if ok { "srv_ok" } else { "srv_down" }, lang, &[]), lang));
        }
        Some(_) => {}
    }
    out.push(result("voice", voice_ready, w(if voice_ready { "voice_ok" } else { "voice_off" }, lang, &[]), lang));
    out.push(result("version", true, p.version.clone(), lang));
    out
}

/// The real self-test: speakers from `crate::audio::list_outputs` are NOT read here (other area); pass
/// them in `outputs`. Sound via `win::volume`, server via the current Remote (blocking, ≤ 20 s), in the
/// current UI language. Call from a worker thread.
pub fn run(cfg: &Config, mic: Option<&dyn MicProbe>, voice_ready: bool, outputs: Vec<String>) -> Vec<Check> {
    let lang = crate::words::current();
    let remote = crate::remote::Remote::current();
    let server = || remote.as_ref().map(|r| crate::remote::block_on(r.device_config()).is_ok()).unwrap_or(false);
    let probes = Probes {
        outputs: &|| outputs.clone(),
        sound_state: &|| crate::win::volume::sound_state(false),
        reachable: &reachable,
        server_ok: if remote.is_some() { Some(&server) } else { None },
        version: crate::updater::current_version(),
    };
    let results = run_with(&cfg.server_url, lang, mic, voice_ready, &probes);
    let summary: Vec<String> = results.iter().map(|c| format!("{} {}", c.key, if c.ok { "ok" } else { "FAIL" })).collect();
    log::info!("self-test: {}", summary.join("; "));
    results
}

/// What goes back to the family's app: `{"results":[{check, ok, detail}], "at": unix seconds}`.
pub fn report(results: &[Check]) -> Value {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    json!({
        "results": results.iter().map(|r| json!({"check": r.name, "ok": r.ok, "detail": r.detail})).collect::<Vec<_>>(),
        "at": at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeMic {
        name: Option<&'static str>,
        silent: bool,
        bg: f32,
    }
    impl MicProbe for FakeMic {
        fn device_name(&self) -> Option<String> {
            self.name.map(str::to_owned)
        }
        fn silent(&self) -> bool {
            self.silent
        }
        fn background(&self) -> f32 {
            self.bg
        }
    }

    fn probes<'a>(
        outputs: &'a dyn Fn() -> Vec<String>,
        sound: &'a dyn Fn() -> Option<(bool, f32)>,
        net: &'a dyn Fn(&str, u16) -> bool,
        server: Option<&'a dyn Fn() -> bool>,
    ) -> Probes<'a> {
        Probes { outputs, sound_state: sound, reachable: net, server_ok: server, version: "0.2.0".into() }
    }

    #[test]
    fn all_good_in_english() {
        let mic = FakeMic { name: Some("USB Mic"), silent: false, bg: 0.01 };
        let srv = || true;
        let p = probes(&|| vec!["Speakers".into()], &|| Some((false, 0.5)), &|_, _| true, Some(&srv));
        let r = run_with("https://alo.example.dev", "en", Some(&mic), true, &p);
        let keys: Vec<&str> = r.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["mic", "hearing", "speaker", "sound", "internet", "server", "voice", "version"]);
        assert!(r.iter().all(|c| c.ok));
        assert_eq!(r[0].name, "Microphone");
        assert_eq!(r[0].detail, "Using USB Mic.");
        assert_eq!(r[2].detail, "1 speaker(s) found.");
        assert_eq!(r[3].detail, "Sound is on (50%).");
        assert_eq!(r[7].detail, "0.2.0");
    }

    #[test]
    fn problems_in_chinese() {
        let mic = FakeMic { name: Some("麦克风A"), silent: true, bg: 0.2 };
        let p = probes(&Vec::new, &|| Some((false, 0.05)), &|_, _| false, None);
        let r = run_with("", "zh", Some(&mic), false, &p);
        assert_eq!(r[0].name, "麦克风");
        assert!(!r[0].ok && r[0].detail.contains("麦克风A"));
        assert!(!r[1].ok);
        assert!(!r[2].ok);
        assert!(!r[3].ok && r[3].detail.contains('5'));
        assert!(!r[4].ok);
        assert_eq!(r[5].key, "server");
        assert!(!r[5].ok);
        assert!(!r[6].ok);
    }

    #[test]
    fn no_mic_no_hearing_row_and_offline_hides_server() {
        let srv = || true;
        let p = probes(&Vec::new, &|| None, &|_, _| false, Some(&srv));
        let r = run_with("https://x.dev", "en", None, true, &p);
        let keys: Vec<&str> = r.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["mic", "speaker", "sound", "internet", "voice", "version"]);
        assert_eq!(r[0].detail, "No microphone found. Plug one in.");
        assert!(r[2].ok, "unknown sound counts as ok");
    }

    #[test]
    fn report_shape() {
        let c = Check { name: "Internet".into(), key: "internet".into(), ok: true, detail: "Connected.".into() };
        let v = report(&[c]);
        assert_eq!(v["results"][0], json!({"check": "Internet", "ok": true, "detail": "Connected."}));
        assert!(v["at"].as_u64().unwrap() > 1_700_000_000);
    }
}
