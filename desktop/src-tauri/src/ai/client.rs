//! The Claude Messages API through the worker proxy (`{server_url}/claude/v1/messages`), by hand:
//! there is no official Rust SDK. Streaming SSE, retries, fallbacks beta, timeouts.
//!
//! Timeouts: connect 15 s, whole request 120 s (the Python SDK default of 600 s hung far too long).
//! Retries: 2, backoff 0.5 s doubling (honouring `retry-after` up to 20 s), on connection errors, 408,
//! 409, 429 (not the worker's daily-cap 429), 5xx and overloaded. A stream is retried only while nothing
//! of the reply has been handed on yet.
use super::prompts::FALLBACK_BETA;
use super::settings::WorkerAuth;
use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::sync::LazyLock;
use std::time::Duration;

pub const USER_AGENT: &str = "Alo/1.0 (Windows helper)";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_RETRIES: u32 = 2;

static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("alo-ai")
        .enable_all()
        .build()
        .expect("ai runtime")
});

/// The area's shared tokio runtime.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    &RUNTIME
}

/// Run a future to completion from any thread (even one inside another runtime): spawned on the
/// area's runtime, the caller waits on a channel.
pub fn block<F>(fut: F) -> F::Output
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    runtime().spawn(async move {
        let _ = tx.send(fut.await);
    });
    rx.recv().expect("ai task ended without a result")
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// Couldn't reach the server, or it timed out (Python `APIConnectionError`).
    Connection(String),
    /// An HTTP error status (or an SSE `error` event mapped to one).
    Status { status: u16, kind: String, message: String, retry_after: Option<f64> },
    /// The reply couldn't be understood.
    Parse(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Connection(m) => write!(f, "connection error: {m}"),
            ApiError::Status { status, message, .. } => write!(f, "Error code: {status} - {message}"),
            ApiError::Parse(m) => write!(f, "bad reply: {m}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn status(&self) -> Option<u16> {
        match self {
            ApiError::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn message(&self) -> String {
        match self {
            ApiError::Status { message, .. } => message.clone(),
            other => other.to_string(),
        }
    }

    /// The worker's `daily spending cap reached`.
    pub fn is_cap(&self) -> bool {
        matches!(self, ApiError::Status { status: 429, message, .. } if message.contains("cap"))
    }

    pub fn is_retryable(&self) -> bool {
        match self {
            ApiError::Connection(_) => true,
            ApiError::Status { status, .. } => match status {
                408 | 409 | 500..=599 => true,
                429 => !self.is_cap(),
                _ => false,
            },
            ApiError::Parse(_) => false,
        }
    }

    fn from_body(status: u16, body: &str, retry_after: Option<f64>) -> Self {
        let parsed: Option<Value> = serde_json::from_str(body).ok();
        let err = parsed.as_ref().and_then(|v| v.get("error"));
        let kind = err.and_then(|e| e.get("type")).and_then(Value::as_str).unwrap_or("").to_owned();
        let message = err
            .and_then(|e| e.get("message").and_then(Value::as_str).map(str::to_owned).or_else(|| e.as_str().map(str::to_owned)))
            .unwrap_or_else(|| body.chars().take(500).collect());
        ApiError::Status { status, kind, message, retry_after }
    }

    /// An SSE `error` event: `{"type":"error","error":{"type":"overloaded_error","message":...}}`.
    fn from_event(data: &Value) -> Self {
        let err = data.get("error").unwrap_or(data);
        let kind = err.get("type").and_then(Value::as_str).unwrap_or("api_error").to_owned();
        let status = match kind.as_str() {
            "overloaded_error" => 529,
            "rate_limit_error" => 429,
            "invalid_request_error" => 400,
            "authentication_error" => 401,
            "permission_error" => 403,
            "not_found_error" => 404,
            "request_too_large" => 413,
            "timeout_error" => 504,
            _ => 500,
        };
        let message = err.get("message").and_then(Value::as_str).unwrap_or("stream error").to_owned();
        ApiError::Status { status, kind, message, retry_after: None }
    }

    fn from_reqwest(e: reqwest::Error) -> Self {
        // reqwest's Display can include the URL; the token is a header, never in the URL.
        if e.is_timeout() {
            ApiError::Connection("timed out".into())
        } else if e.is_decode() {
            ApiError::Parse(e.to_string())
        } else {
            ApiError::Connection(e.to_string())
        }
    }
}

/// opus / fable / sonnet get the server-side fallback (body `fallbacks` + beta header); Haiku neither.
pub fn wants_fallback(model: &str) -> bool {
    ["claude-opus", "claude-fable", "claude-sonnet"].iter().any(|p| model.starts_with(p))
}

/// Adds `"fallbacks": "default"` when the model wants it; returns the beta header value to send.
pub fn apply_fallback(body: &mut Value) -> Option<&'static str> {
    let model = body.get("model").and_then(Value::as_str).unwrap_or("").to_owned();
    if wants_fallback(&model) {
        if let Value::Object(o) = body {
            o.insert("fallbacks".into(), json!("default"));
        }
        Some(FALLBACK_BETA)
    } else {
        None
    }
}

/// One server-sent event: the `event:` name (or the data's `type`) and its JSON data.
#[derive(Debug, Clone, PartialEq)]
pub struct SseEvent {
    pub event: String,
    pub data: Value,
}

/// Incremental SSE parser (bytes in, events out). Handles `\n` and `\r\n`, comments, multi-line data.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: String,
    data: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=nl).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.is_empty() {
                if let Some(ev) = self.dispatch() {
                    out.push(ev);
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = match line.find(':') {
                Some(i) => {
                    let v = &line[i + 1..];
                    (&line[..i], v.strip_prefix(' ').unwrap_or(v))
                }
                None => (line.as_str(), ""),
            };
            match field {
                "event" => self.event = value.to_owned(),
                "data" => {
                    if !self.data.is_empty() {
                        self.data.push('\n');
                    }
                    self.data.push_str(value);
                }
                _ => {}
            }
        }
        out
    }

    /// Anything left when the body ends.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if !self.buf.is_empty() {
            let rest = std::mem::take(&mut self.buf);
            let mut evs = self.push(&rest);
            evs.extend(self.push(b"\n\n"));
            return evs.pop();
        }
        self.dispatch()
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let event = std::mem::take(&mut self.event);
        let data = std::mem::take(&mut self.data);
        if data.is_empty() {
            return None;
        }
        let data: Value = serde_json::from_str(&data).unwrap_or(Value::String(data));
        let event = if event.is_empty() {
            data.get("type").and_then(Value::as_str).unwrap_or("message").to_owned()
        } else {
            event
        };
        Some(SseEvent { event, data })
    }
}

/// What a streamed event meant for the caller.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    BlockStart,
    Other,
}

/// Builds the final message from stream events, the way the SDK's accumulator does. Unknown block
/// types are kept unchanged so they round-trip to the next request.
#[derive(Default)]
pub struct MessageBuilder {
    message: Map<String, Value>,
    blocks: Vec<Value>,
    json_parts: HashMap<usize, String>,
    pub stopped: bool,
}

fn merge_usage(into: &mut Map<String, Value>, usage: &Value) {
    if let Value::Object(u) = usage {
        let entry = into.entry("usage").or_insert_with(|| json!({}));
        if let Value::Object(target) = entry {
            for (k, v) in u {
                if !v.is_null() {
                    target.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

impl MessageBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(&mut self, ev: &SseEvent) -> Result<Delta, ApiError> {
        let d = &ev.data;
        let index = d.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        match ev.event.as_str() {
            "message_start" => {
                if let Some(Value::Object(m)) = d.get("message") {
                    self.message = m.clone();
                    if let Some(Value::Array(c)) = m.get("content") {
                        self.blocks = c.clone();
                    }
                }
                Ok(Delta::Other)
            }
            "content_block_start" => {
                let block = d.get("content_block").cloned().unwrap_or_else(|| json!({}));
                while self.blocks.len() <= index {
                    self.blocks.push(json!({}));
                }
                self.blocks[index] = block;
                Ok(Delta::BlockStart)
            }
            "content_block_delta" => {
                let delta = d.get("delta").cloned().unwrap_or_default();
                let Some(block) = self.blocks.get_mut(index) else { return Ok(Delta::Other) };
                let kind = delta.get("type").and_then(Value::as_str).unwrap_or("");
                let append = |block: &mut Value, field: &str, s: &str| {
                    let cur = block.get(field).and_then(Value::as_str).unwrap_or("").to_owned();
                    block[field] = Value::String(cur + s);
                };
                match kind {
                    "text_delta" => {
                        let t = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        append(block, "text", t);
                        Ok(Delta::Text(t.to_owned()))
                    }
                    "input_json_delta" => {
                        let p = delta.get("partial_json").and_then(Value::as_str).unwrap_or("");
                        self.json_parts.entry(index).or_default().push_str(p);
                        Ok(Delta::Other)
                    }
                    "thinking_delta" => {
                        append(block, "thinking", delta.get("thinking").and_then(Value::as_str).unwrap_or(""));
                        Ok(Delta::Other)
                    }
                    "signature_delta" => {
                        append(block, "signature", delta.get("signature").and_then(Value::as_str).unwrap_or(""));
                        Ok(Delta::Other)
                    }
                    "citations_delta" => {
                        if let Some(c) = delta.get("citation") {
                            match block.get_mut("citations") {
                                Some(Value::Array(a)) => a.push(c.clone()),
                                _ => block["citations"] = json!([c]),
                            }
                        }
                        Ok(Delta::Other)
                    }
                    _ => Ok(Delta::Other),
                }
            }
            "content_block_stop" => {
                if let Some(raw) = self.json_parts.remove(&index)
                    && let Some(block) = self.blocks.get_mut(index)
                {
                    let input = if raw.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(&raw).map_err(|e| ApiError::Parse(format!("tool input: {e}")))?
                    };
                    block["input"] = input;
                }
                Ok(Delta::Other)
            }
            "message_delta" => {
                if let Some(Value::Object(delta)) = d.get("delta") {
                    for (k, v) in delta {
                        self.message.insert(k.clone(), v.clone());
                    }
                }
                if let Some(u) = d.get("usage") {
                    merge_usage(&mut self.message, u);
                }
                Ok(Delta::Other)
            }
            "message_stop" => {
                self.stopped = true;
                Ok(Delta::Other)
            }
            "error" => Err(ApiError::from_event(d)),
            _ => Ok(Delta::Other),
        }
    }

    pub fn finish(mut self) -> Value {
        self.message.insert("content".into(), Value::Array(self.blocks));
        Value::Object(self.message)
    }
}

/// All text blocks joined with a space, trimmed (Python `_text`).
pub fn text_of(message: &Value) -> String {
    message
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn stop_reason(message: &Value) -> &str {
    message.get("stop_reason").and_then(Value::as_str).unwrap_or("")
}

/// Messages from a running stream to the session thread.
#[derive(Debug)]
pub enum StreamMsg {
    Event(SseEvent),
    Done(Result<(), ApiError>),
}

/// A running stream; dropping it aborts the HTTP request at once.
pub struct StreamHandle {
    pub rx: crossbeam_channel::Receiver<StreamMsg>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone)]
pub struct ClaudeClient {
    base: String,
    token: String,
    http: reqwest::Client,
    backoff: Duration,
}

impl ClaudeClient {
    /// `{server_url}/claude` with the device token as the API key.
    pub fn new(auth: &WorkerAuth) -> Self {
        Self::with_base(format!("{}/claude", auth.server_url), auth.token())
    }

    pub fn with_base(base: impl Into<String>, token: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .build()
            .expect("http client");
        Self { base: base.into().trim_end_matches('/').to_owned(), token: token.into(), http, backoff: Duration::from_millis(500) }
    }

    #[cfg(test)]
    pub fn with_backoff(mut self, d: Duration) -> Self {
        self.backoff = d;
        self
    }

    fn request(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut body = body.clone();
        let beta = apply_fallback(&mut body);
        let mut req = self
            .http
            .post(format!("{}/v1/messages", self.base))
            .header("content-type", "application/json")
            .header("x-api-key", &self.token)
            .header("anthropic-version", ANTHROPIC_VERSION);
        if let Some(b) = beta {
            req = req.header("anthropic-beta", b);
        }
        req.body(serde_json::to_vec(&body).unwrap_or_default())
    }

    fn wait_before_retry(&self, attempt: u32, err: &ApiError) -> Duration {
        if let ApiError::Status { retry_after: Some(s), .. } = err
            && *s >= 0.0
            && *s <= 20.0
        {
            return Duration::from_secs_f64(*s);
        }
        (self.backoff * 2u32.pow(attempt)).min(Duration::from_secs(8))
    }

    async fn send_once(&self, body: &Value) -> Result<reqwest::Response, ApiError> {
        let resp = self.request(body).send().await.map_err(ApiError::from_reqwest)?;
        if resp.status().is_success() {
            return Ok(resp);
        }
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<f64>().ok());
        let text = resp.text().await.unwrap_or_default();
        Err(ApiError::from_body(status, &text, retry_after))
    }

    /// A non-streaming request; returns the message JSON.
    pub async fn create(&self, body: Value) -> Result<Value, ApiError> {
        let mut attempt = 0;
        loop {
            let result = async {
                let resp = self.send_once(&body).await?;
                resp.json::<Value>().await.map_err(ApiError::from_reqwest)
            }
            .await;
            match result {
                Err(e) if e.is_retryable() && attempt < MAX_RETRIES => {
                    log::info!("claude request failed ({}), retrying", e.status().map(|s| s.to_string()).unwrap_or_else(|| "connection".into()));
                    tokio::time::sleep(self.wait_before_retry(attempt, &e)).await;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    pub fn create_blocking(&self, body: Value) -> Result<Value, ApiError> {
        let this = self.clone();
        block(async move { this.create(body).await })
    }

    /// Start a streamed request on the area runtime; events arrive on the handle's channel.
    pub fn start_stream(&self, mut body: Value) -> StreamHandle {
        if let Value::Object(o) = &mut body {
            o.insert("stream".into(), json!(true));
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let this = self.clone();
        let task = runtime().spawn(async move {
            let r = this.stream_into(&body, &tx).await;
            let _ = tx.send(StreamMsg::Done(r));
        });
        StreamHandle { rx, task }
    }

    async fn stream_into(&self, body: &Value, tx: &crossbeam_channel::Sender<StreamMsg>) -> Result<(), ApiError> {
        let mut attempt = 0;
        loop {
            match self.stream_attempt(body, tx).await {
                Err((e, false)) if e.is_retryable() && attempt < MAX_RETRIES => {
                    log::info!("claude stream failed before the reply ({e}), retrying");
                    tokio::time::sleep(self.wait_before_retry(attempt, &e)).await;
                    attempt += 1;
                }
                Err((e, _)) => return Err(e),
                Ok(()) => return Ok(()),
            }
        }
    }

    /// Err((error, committed)): committed = events of the reply were already handed on (no retry).
    async fn stream_attempt(
        &self,
        body: &Value,
        tx: &crossbeam_channel::Sender<StreamMsg>,
    ) -> Result<(), (ApiError, bool)> {
        let resp = self.send_once(body).await.map_err(|e| (e, false))?;
        let mut bytes = resp.bytes_stream();
        let mut parser = SseParser::new();
        // Hold message_start/ping until the first content event, so an early `error` can be retried.
        let mut held: Vec<SseEvent> = Vec::new();
        let mut committed = false;
        let mut stopped = false;
        let mut handle = |ev: SseEvent, held: &mut Vec<SseEvent>, committed: &mut bool| -> Result<(), ApiError> {
            if ev.event == "error" {
                return Err(ApiError::from_event(&ev.data));
            }
            if ev.event == "message_stop" {
                stopped = true;
            }
            if !*committed {
                let content = ev.event.starts_with("content_block") || ev.event == "message_delta" || ev.event == "message_stop";
                if !content {
                    held.push(ev);
                    return Ok(());
                }
                *committed = true;
                for h in held.drain(..) {
                    let _ = tx.send(StreamMsg::Event(h));
                }
            }
            let _ = tx.send(StreamMsg::Event(ev));
            Ok(())
        };
        while let Some(chunk) = bytes.next().await {
            let chunk = chunk.map_err(|e| (ApiError::from_reqwest(e), committed))?;
            for ev in parser.push(&chunk) {
                handle(ev, &mut held, &mut committed).map_err(|e| (e, committed))?;
            }
        }
        if let Some(ev) = parser.finish() {
            handle(ev, &mut held, &mut committed).map_err(|e| (e, committed))?;
        }
        for h in held.drain(..) {
            let _ = tx.send(StreamMsg::Event(h));
        }
        if !stopped {
            return Err((ApiError::Connection("the reply stopped part way".into()), committed));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn fallback_only_for_big_models() {
        let mut b = json!({"model": "claude-opus-5-5"});
        assert_eq!(apply_fallback(&mut b), Some(FALLBACK_BETA));
        assert_eq!(b["fallbacks"], "default");
        let mut b = json!({"model": "claude-sonnet-5-5"});
        assert!(apply_fallback(&mut b).is_some());
        let mut b = json!({"model": "claude-haiku-5-5"});
        assert_eq!(apply_fallback(&mut b), None);
        assert!(b.get("fallbacks").is_none());
    }

    #[test]
    fn errors_classify() {
        let cap = ApiError::from_body(429, r#"{"type":"error","error":{"type":"rate_limit_error","message":"daily spending cap reached"}}"#, None);
        assert!(cap.is_cap());
        assert!(!cap.is_retryable());
        assert_eq!(cap.message(), "daily spending cap reached");
        let busy = ApiError::from_body(429, "{}", Some(2.0));
        assert!(busy.is_retryable() && !busy.is_cap());
        assert!(ApiError::from_body(529, "overloaded", None).is_retryable());
        assert!(!ApiError::from_body(400, "bad", None).is_retryable());
        assert!(ApiError::Connection("x".into()).is_retryable());
        let ev = ApiError::from_event(&json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}));
        assert_eq!(ev.status(), Some(529));
        assert!(ev.is_retryable());
    }

    fn sse(text: &str) -> Vec<SseEvent> {
        let mut p = SseParser::new();
        let mut out = Vec::new();
        // feed in awkward pieces to exercise buffering
        for chunk in text.as_bytes().chunks(7) {
            out.extend(p.push(chunk));
        }
        out.extend(p.finish());
        out
    }

    pub(crate) const TOOL_STREAM: &str = "event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-haiku-5-5\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":120,\"cache_read_input_tokens\":100,\"output_tokens\":1}}}\r\n\r\n\
: a comment\n\
event: ping\ndata: {\"type\": \"ping\"}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Opening your \"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"email.\"}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"remember\",\"input\":{}}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"note\\\": \\\"Uses \"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"Edge\\\"}\"}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":42}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    #[test]
    fn sse_text_and_tool_use() {
        let events = sse(TOOL_STREAM);
        assert_eq!(events.len(), 13);
        assert_eq!(events[0].event, "message_start");
        assert_eq!(events[1].event, "ping");
        let mut b = MessageBuilder::new();
        let mut text = String::new();
        let mut starts = 0;
        for ev in &events {
            match b.apply(ev).unwrap() {
                Delta::Text(t) => text.push_str(&t),
                Delta::BlockStart => starts += 1,
                Delta::Other => {}
            }
        }
        assert!(b.stopped);
        assert_eq!(text, "Opening your email.");
        assert_eq!(starts, 2);
        let m = b.finish();
        assert_eq!(stop_reason(&m), "tool_use");
        assert_eq!(m["usage"]["input_tokens"], 120);
        assert_eq!(m["usage"]["cache_read_input_tokens"], 100);
        assert_eq!(m["usage"]["output_tokens"], 42);
        assert_eq!(m["content"][0], json!({"type": "text", "text": "Opening your email."}));
        assert_eq!(m["content"][1]["input"], json!({"note": "Uses Edge"}));
        assert_eq!(m["content"][1]["id"], "toolu_1");
        assert_eq!(text_of(&m), "Opening your email.");
    }

    #[test]
    fn sse_stop_reasons_unknown_blocks_and_errors() {
        let s = "data: {\"type\":\"message_start\",\"message\":{\"content\":[],\"usage\":{}}}\n\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hmm\"}}\n\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"mystery\",\"x\":1}}\n\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\"},\"usage\":{\"output_tokens\":3}}\n\n\
data: {\"type\":\"message_stop\"}";
        let mut b = MessageBuilder::new();
        for ev in sse(s) {
            b.apply(&ev).unwrap();
        }
        let m = b.finish();
        assert_eq!(stop_reason(&m), "refusal");
        assert_eq!(m["content"][0], json!({"type": "thinking", "thinking": "hmm", "signature": "sig"}));
        assert_eq!(m["content"][1], json!({"type": "mystery", "x": 1}));
        assert_eq!(text_of(&m), "");

        let err = sse("event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n");
        let e = MessageBuilder::new().apply(&err[0]).unwrap_err();
        assert_eq!(e.status(), Some(529));
        assert_eq!(e.message(), "Overloaded");
    }
}
