//! system area: talking to the family's server (port of helper/remote.py; controller.md §4–5,
//! worker/src/index.ts). Async (reqwest). The device token lives in the SAME DPAPI file as the Python
//! app (`%APPDATA%\Alo\device.key`), so pairing carries over.
//!
//! Deviations / additions to contract.md:
//! - Calls return `Result<_, RemoteError>` (a std error, so `?` into anyhow works). `RemoteError::
//!   Unauthorized` is HTTP 401 (unknown or revoked token: start pairing again).
//! - `register(&self)` also saves the new token (file + this Remote) and returns `Registration`.
//! - `patch_settings(body)` takes the body already shaped `{"settings": {...}}` (a bare object is
//!   wrapped). `save_settings` returns the server's answer (`{ok, settings}`): the core can clear
//!   `help_key_push` when `settings.help_key` matches (bug 10).
//! - Extra: `alert` (bool, never fails), `activity`, `decide`, `claude_base_url`, `block_on` for worker
//!   threads, `load_token`/`save_token`.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use parking_lot::RwLock;

/// Cloudflare turns away default user agents (error 1010).
pub const USER_AGENT: &str = "Alo/1.0 (Windows helper)";
pub const TIMEOUT: Duration = Duration::from_secs(20);
pub const RUSTDESK_HANDOFF: &str = r"C:\ProgramData\Alo\rustdesk.json";
/// Used when no server address is configured anywhere.
pub const DEFAULT_SERVER: &str = "https://alo.blueprintlab.workers.dev";

#[derive(Debug, Clone)]
pub enum RemoteError {
    /// HTTP 401: missing, unknown or revoked device token.
    Unauthorized(String),
    /// Any other non-2xx answer; `detail` is the server's message.
    Http { status: u16, detail: String },
    /// No connection, DNS, TLS, timeout.
    Network(String),
    /// A body we couldn't understand, or no token when one is needed.
    Other(String),
}

impl RemoteError {
    pub fn status(&self) -> Option<u16> {
        match self {
            RemoteError::Unauthorized(_) => Some(401),
            RemoteError::Http { status, .. } => Some(*status),
            _ => None,
        }
    }
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, RemoteError::Unauthorized(_))
    }
    pub fn is_network(&self) -> bool {
        matches!(self, RemoteError::Network(_))
    }
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteError::Unauthorized(d) => write!(f, "HTTP 401: {d}"),
            RemoteError::Http { status, detail } => write!(f, "HTTP {status}: {detail}"),
            RemoteError::Network(d) => write!(f, "network: {d}"),
            RemoteError::Other(d) => write!(f, "{d}"),
        }
    }
}
impl std::error::Error for RemoteError {}

/// The HTTP status of an anyhow error that came from here, if any.
pub fn status_of(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<RemoteError>().and_then(RemoteError::status)
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub token: String,
    pub match_code: String,
}

// --- the device token (DPAPI, same file as Python) ---

pub fn token_path() -> PathBuf {
    crate::paths::data_dir().join("device.key")
}

pub fn load_token_from(path: &Path) -> Option<String> {
    let blob = std::fs::read(path).ok()?;
    let plain = crate::win::dpapi::unprotect(&blob).ok()?;
    String::from_utf8(plain).ok().filter(|t| !t.is_empty())
}

pub fn save_token_to(path: &Path, token: &str) -> anyhow::Result<()> {
    let blob = crate::win::dpapi::protect(token.as_bytes())?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, blob)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load_token() -> Option<String> {
    load_token_from(&token_path())
}

pub fn save_token(token: &str) -> anyhow::Result<()> {
    save_token_to(&token_path(), token)
}

static CURRENT: RwLock<Option<Arc<Remote>>> = RwLock::new(None);

/// One shared runtime for blocking callers (`block_on`).
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("remote")
        .enable_all()
        .build()
        .expect("tokio runtime")
});

/// Run a future to completion from a plain (worker) thread. Safe to call from inside a tokio runtime
/// too (it then blocks a helper thread instead of the runtime).
pub fn block_on<F>(fut: F) -> F::Output
where
    F: std::future::Future + Send,
    F::Output: Send,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| s.spawn(|| RUNTIME.block_on(fut)).join().expect("block_on thread"))
    } else {
        RUNTIME.block_on(fut)
    }
}

/// The shared runtime's handle (for spawning background tasks).
pub fn runtime() -> tokio::runtime::Handle {
    RUNTIME.handle().clone()
}

pub struct Remote {
    url: String,
    token: RwLock<Option<String>>,
    client: reqwest::Client,
}

impl Remote {
    pub fn new(server_url: &str, token: Option<String>) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Remote { url: server_url.trim_end_matches('/').to_owned(), token: RwLock::new(token), client }
    }

    /// A Remote for the configured server with the saved token (may be unpaired: `token()` empty).
    pub fn from_saved() -> Arc<Self> {
        Arc::new(Self::new(&Self::server_url(), load_token()))
    }

    /// The process-wide Remote, only while it holds a token (None when unpaired).
    pub fn current() -> Option<Arc<Remote>> {
        CURRENT.read().clone().filter(|r| r.has_token())
    }

    /// The process-wide Remote even when unpaired (for the pairing flow).
    pub fn current_any() -> Option<Arc<Remote>> {
        CURRENT.read().clone()
    }

    pub fn set_current(r: Arc<Remote>) {
        *CURRENT.write() = Some(r);
    }

    /// The server address: the current Remote's, else server.json / HELPER_SERVER_URL, else the saved
    /// config's, else the default server.
    pub fn server_url() -> String {
        if let Some(r) = CURRENT.read().as_ref() {
            return r.url.clone();
        }
        let b = crate::config::bundled_server_url();
        if !b.is_empty() {
            return b;
        }
        let saved = std::fs::read_to_string(crate::paths::config_file())
            .ok()
            .and_then(|t| crate::config::parse(&t).ok())
            .map(|c| c.server_url)
            .unwrap_or_default();
        if !saved.is_empty() { saved } else { DEFAULT_SERVER.to_owned() }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// The device token ("" when unpaired). Never log it.
    pub fn token(&self) -> String {
        self.token.read().clone().unwrap_or_default()
    }

    pub fn has_token(&self) -> bool {
        self.token.read().as_deref().is_some_and(|t| !t.is_empty())
    }

    /// Set (and save) or clear this Remote's token.
    pub fn set_token(&self, token: Option<String>) -> anyhow::Result<()> {
        if let Some(t) = &token {
            save_token(t)?;
        }
        *self.token.write() = token;
        Ok(())
    }

    /// Delete the saved token and clear it from the current Remote (revoked / unknown device).
    pub fn forget_token() {
        let _ = std::fs::remove_file(token_path());
        if let Some(r) = CURRENT.read().as_ref() {
            *r.token.write() = None;
        }
    }

    /// `wss://<server>/api/device/ws`.
    pub fn live_url(&self) -> String {
        live_url_of(&self.url)
    }

    /// Base URL for the Claude pass-through (`<server>/claude`; the SDK path is `/v1/messages`). Send the
    /// token as `x-api-key`.
    pub fn claude_base_url(&self) -> String {
        format!("{}/claude", self.url)
    }

    /// Build one request (no network). Public for tests.
    pub fn build(&self, method: reqwest::Method, path: &str, body: Option<&Value>, timeout: Duration) -> reqwest::Result<reqwest::Request> {
        let mut rb = self
            .client
            .request(method, format!("{}{}", self.url, path))
            .header("Content-Type", "application/json")
            .header("User-Agent", USER_AGENT)
            .timeout(timeout);
        if let Some(t) = self.token.read().as_deref().filter(|t| !t.is_empty()) {
            rb = rb.header("Authorization", format!("Bearer {t}"));
        }
        if let Some(b) = body {
            rb = rb.body(serde_json::to_vec(b).unwrap_or_default());
        }
        rb.build()
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<&Value>, timeout: Duration) -> Result<Value, RemoteError> {
        let req = self.build(method, path, body, timeout).map_err(|e| RemoteError::Other(e.to_string()))?;
        let resp = self.client.execute(req).await.map_err(|e| RemoteError::Network(e.without_url().to_string()))?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|e| RemoteError::Network(e.without_url().to_string()))?;
        if !(200..300).contains(&status) {
            let detail = error_detail(&bytes);
            return Err(if status == 401 { RemoteError::Unauthorized(detail) } else { RemoteError::Http { status, detail } });
        }
        if bytes.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(json!({}));
        }
        serde_json::from_slice(&bytes).map_err(|e| RemoteError::Other(format!("bad answer from the server: {e}")))
    }

    /// The installer ran again on a paired PC and set a new RustDesk password: tell the server, then
    /// delete the file. (It used to stay on the disk, and the family app kept the old password.)
    pub async fn send_handoff(&self) {
        let f = Path::new(RUSTDESK_HANDOFF);
        if !f.exists() {
            return;
        }
        let body = register_body("", f);
        match self.call(reqwest::Method::POST, "/api/device/remote", Some(&body), TIMEOUT).await {
            Ok(_) => match std::fs::remove_file(f) {
                Ok(()) => log::info!("remote help details sent; the hand-off file is gone"),
                Err(e) => log::warn!("couldn't delete the RustDesk hand-off file: {e}"),
            },
            Err(e) => log::warn!("couldn't send the remote help details: {e}"),
        }
    }

    // --- first run ---

    /// Register this PC: `{token, match_code}`. Sends the computer name and the installer's RustDesk
    /// hand-off (then deletes that file whatever happened). Saves the new token.
    pub async fn register(&self) -> Result<Registration, RemoteError> {
        let handoff = Path::new(RUSTDESK_HANDOFF);
        let body = register_body(&crate::win::computer_name(), handoff);
        let result = self.call(reqwest::Method::POST, "/api/device/register", Some(&body), TIMEOUT).await;
        if handoff.exists() {
            if let Err(e) = std::fs::remove_file(handoff) {
                log::warn!("couldn't delete the RustDesk hand-off file: {e}");
            }
        }
        let v = result?;
        let token = v.get("token").and_then(Value::as_str).unwrap_or_default().to_owned();
        if token.is_empty() {
            return Err(RemoteError::Other("the server sent no token".into()));
        }
        let match_code = match v.get("match_code") {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        self.set_token(Some(token.clone())).map_err(|e| RemoteError::Other(format!("couldn't save the token: {e}")))?;
        Ok(Registration { token, match_code })
    }

    // --- after pairing ---

    /// `GET /api/device/config`: pending `{status:"pending", match_code}` or active `{status:"active", ...}`.
    pub async fn device_config(&self) -> Result<Value, RemoteError> {
        self.call(reqwest::Method::GET, "/api/device/config", None, TIMEOUT).await
    }

    /// `PATCH /api/device/settings` and return the server's `{ok, settings}`.
    pub async fn save_settings(&self, body: Value) -> Result<Value, RemoteError> {
        let body = if body.get("settings").is_some() { body } else { json!({ "settings": body }) };
        self.call(reqwest::Method::PATCH, "/api/device/settings", Some(&body), TIMEOUT).await
    }

    pub async fn patch_settings(&self, body: Value) -> Result<(), RemoteError> {
        self.save_settings(body).await.map(|_| ())
    }

    /// `POST /api/device/report {kind, data}` (kind "self_test" | "devices").
    pub async fn report(&self, kind: &str, data: Value) -> Result<(), RemoteError> {
        self.call(reqwest::Method::POST, "/api/device/report", Some(&json!({"kind": kind, "data": data})), TIMEOUT)
            .await
            .map(|_| ())
    }

    /// `POST /api/device/forget`: uninstalled with its data, so the family's list drops this PC.
    pub async fn forget(&self) -> Result<(), RemoteError> {
        self.call(reqwest::Method::POST, "/api/device/forget", None, TIMEOUT).await.map(|_| ())
    }

    /// Tell the family (`POST /api/device/alert`, urgent false). Err unless the server says it was sent.
    pub async fn notify(&self, subject: &str, text: &str, kind: &str) -> Result<(), RemoteError> {
        let v = self
            .call(
                reqwest::Method::POST,
                "/api/device/alert",
                Some(&json!({"title": subject, "message": text, "urgent": false, "kind": kind})),
                TIMEOUT,
            )
            .await?;
        if v.get("sent").and_then(Value::as_bool) == Some(true) { Ok(()) } else { Err(RemoteError::Other("alert not sent".into())) }
    }

    /// Python's `alert()`: true if sent; failures are logged and give false.
    pub async fn alert(&self, title: &str, message: &str, urgent: bool, kind: &str) -> bool {
        let r = self
            .call(
                reqwest::Method::POST,
                "/api/device/alert",
                Some(&json!({"title": title, "message": message, "urgent": urgent, "kind": kind})),
                TIMEOUT,
            )
            .await;
        match r {
            Ok(v) => v.get("sent").and_then(Value::as_bool).unwrap_or(false),
            Err(e) => {
                log::warn!("alert failed: {e}");
                false
            }
        }
    }

    /// What she asked and what Alo said, for the family's feed. Failures logged at info.
    pub async fn activity(&self, question: &str, answer: &str) {
        let body = json!({"question": question, "answer": answer});
        if let Err(e) = self.call(reqwest::Method::POST, "/api/device/activity", Some(&body), TIMEOUT).await {
            log::info!("activity not sent: {e}");
        }
    }

    /// The decision model's chance of "yes" for a screenshot (`data:image/jpeg;base64,...`). 15 s.
    pub async fn decide(&self, image_data_url: &str, question: &str) -> Result<f32, RemoteError> {
        let body = json!({"image": image_data_url, "question": question});
        let v = self.call(reqwest::Method::POST, "/api/device/decide", Some(&body), Duration::from_secs(15)).await?;
        v.get("yes").and_then(Value::as_f64).map(|f| f as f32).ok_or_else(|| RemoteError::Other("no 'yes' in the answer".into()))
    }
}

pub fn live_url_of(server_url: &str) -> String {
    let u = server_url.trim_end_matches('/');
    let u = if let Some(rest) = u.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = u.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        u.to_owned()
    };
    format!("{u}/api/device/ws")
}

/// The register body: computer name plus the RustDesk hand-off file's fields if present.
pub fn register_body(computer_name: &str, handoff: &Path) -> Value {
    let mut body = json!({"computer_name": computer_name});
    if let Ok(text) = std::fs::read_to_string(handoff) {
        match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(m)) => {
                for (k, v) in m {
                    body[k] = v;
                }
            }
            _ => log::warn!("couldn't read RustDesk details"),
        }
    }
    body
}

/// The message from an error body: `{"detail"}`, Claude-shaped `{"error":{"message"}}`, or the text.
pub fn error_detail(bytes: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        if let Some(d) = v.get("detail").and_then(Value::as_str) {
            return d.to_owned();
        }
        if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
            return m.to_owned();
        }
    }
    String::from_utf8_lossy(bytes).chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_built_like_python() {
        let r = Remote::new("https://alo.example.dev/", Some("tok123".into()));
        let req = r.build(reqwest::Method::PATCH, "/api/device/settings", Some(&json!({"settings": {"font_size": 24}})), TIMEOUT).unwrap();
        assert_eq!(req.method(), reqwest::Method::PATCH);
        assert_eq!(req.url().as_str(), "https://alo.example.dev/api/device/settings");
        let h = req.headers();
        assert_eq!(h["content-type"], "application/json");
        assert_eq!(h["user-agent"], USER_AGENT);
        assert_eq!(h["authorization"], "Bearer tok123");
        let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body, json!({"settings": {"font_size": 24}}));
        assert_eq!(req.timeout(), Some(&TIMEOUT));

        let unpaired = Remote::new("https://alo.example.dev", None);
        let req = unpaired.build(reqwest::Method::GET, "/api/device/config", None, TIMEOUT).unwrap();
        assert!(req.headers().get("authorization").is_none());
        assert!(req.body().is_none());
    }

    #[test]
    fn urls() {
        assert_eq!(live_url_of("https://a.b.dev/"), "wss://a.b.dev/api/device/ws");
        assert_eq!(live_url_of("http://localhost:8787"), "ws://localhost:8787/api/device/ws");
        let r = Remote::new("https://a.b.dev", None);
        assert_eq!(r.claude_base_url(), "https://a.b.dev/claude");
        assert!(!r.has_token());
        assert_eq!(r.token(), "");
    }

    #[test]
    fn error_details() {
        assert_eq!(error_detail(br#"{"detail":"unknown device"}"#), "unknown device");
        assert_eq!(
            error_detail(br#"{"type":"error","error":{"type":"rate_limit_error","message":"daily spending cap reached"}}"#),
            "daily spending cap reached"
        );
        assert_eq!(error_detail(b"error code: 1010"), "error code: 1010");
        let e: anyhow::Error = RemoteError::Unauthorized("unknown device".into()).into();
        assert_eq!(status_of(&e), Some(401));
    }

    #[test]
    fn register_body_merges_handoff() {
        let d = std::env::temp_dir().join(format!("alo-remote-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("rustdesk.json");
        assert_eq!(register_body("PC1", &f), json!({"computer_name": "PC1"}));
        std::fs::write(&f, "\u{feff}{\"rustdesk_id\": \"123\", \"rustdesk_password\": \"pw\"}").unwrap();
        let b = register_body("PC1", &f);
        assert_eq!(b["rustdesk_id"], "123");
        assert_eq!(b["computer_name"], "PC1");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn token_file_round_trip() {
        let d = std::env::temp_dir().join(format!("alo-token-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("device.key");
        assert_eq!(load_token_from(&p), None);
        save_token_to(&p, "abcDEF_123-xyz").unwrap();
        assert_eq!(load_token_from(&p).as_deref(), Some("abcDEF_123-xyz"));
        std::fs::write(&p, b"junk").unwrap();
        if cfg!(windows) {
            assert_eq!(load_token_from(&p), None);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn block_on_works_inside_and_outside_a_runtime() {
        assert_eq!(block_on(async { 2 + 2 }), 4);
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        rt.block_on(async { assert_eq!(block_on(async { 3 }), 3) });
    }
}
