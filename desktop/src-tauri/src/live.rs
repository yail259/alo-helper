//! system area: the PC's live line to the server (port of helper/live.py; controller.md §6,
//! worker/src/live.ts). A WebSocket to `wss://<server>/api/device/ws` with `Authorization: Bearer
//! <token>`, on its own "live-link" thread, so it never blocks the caller. Every JSON message arrives on
//! the returned crossbeam channel.
//!
//! Loop: connect (20 s open timeout); receive with a 5 s tick; send text "ping" every 30 s; on failure
//! wait 2, 4, 8 ... 120 s (reset to 2 after a successful connect).
//! - Close code 4001 (family removed this PC) -> `{"type":"revoked"}` and the thread ends.
//! - Fix for bug 9: a refused upgrade (HTTP 403, e.g. revoked while offline) asks `GET
//!   /api/device/config`; a 401 there also yields `{"type":"revoked"}` and ends.
//! - The thread also ends when the receiver is dropped or `LiveLink::stop()` is called.

use crate::remote::{Remote, USER_AGENT};
use crossbeam_channel::{Receiver, Sender, unbounded};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

pub const FIRST_DELAY: f64 = 2.0;
pub const MAX_DELAY: f64 = 120.0;
const PING_EVERY: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(5);
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);

/// The next backoff delay.
pub fn next_delay(delay: f64) -> f64 {
    (delay * 2.0).min(MAX_DELAY)
}

/// A running live line. Dropping it does NOT stop the line; call `stop()`.
pub struct LiveLink {
    stop: Arc<AtomicBool>,
    pub messages: Receiver<Value>,
}

impl LiveLink {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Start the live line; messages arrive on the receiver. Ends by itself on revocation or when the
/// receiver is dropped.
pub fn start_live(remote: Arc<Remote>) -> Receiver<Value> {
    start(remote).messages
}

/// Same, with a handle that can stop it.
pub fn start(remote: Arc<Remote>) -> LiveLink {
    let (tx, rx) = unbounded();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let spawned = std::thread::Builder::new().name("live-link".into()).spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                log::error!("live link can't start: {e}");
                return;
            }
        };
        rt.block_on(run(remote, tx, stop2));
    });
    if let Err(e) = spawned {
        log::error!("live link can't start: {e}");
    }
    LiveLink { stop, messages: rx }
}

enum Ended {
    /// The line dropped; try again later.
    Retry,
    /// Revoked, stopped, or nobody is listening: end the thread.
    Finish,
}

async fn run(remote: Arc<Remote>, tx: Sender<Value>, stop: Arc<AtomicBool>) {
    let mut delay = FIRST_DELAY;
    while !stop.load(Ordering::SeqCst) {
        let (ended, connected) = session(&remote, &tx, &stop).await;
        if connected {
            delay = FIRST_DELAY;
        }
        if let Ended::Finish = ended {
            return;
        }
        // wait `delay`, checking for stop every 0.5 s
        let until = Instant::now() + Duration::from_secs_f64(delay);
        while Instant::now() < until {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        delay = next_delay(delay);
    }
}

fn revoked(tx: &Sender<Value>) -> Ended {
    let _ = tx.send(json!({"type": "revoked"}));
    Ended::Finish
}

/// One connection. Returns how it ended and whether it had connected.
async fn session(remote: &Arc<Remote>, tx: &Sender<Value>, stop: &AtomicBool) -> (Ended, bool) {
    if !remote.has_token() {
        log::info!("live link: no token yet");
        return (Ended::Retry, false);
    }
    let mut req = match remote.live_url().into_client_request() {
        Ok(r) => r,
        Err(e) => {
            log::warn!("live link: bad address: {e}");
            return (Ended::Retry, false);
        }
    };
    let token = remote.token();
    if let Ok(v) = format!("Bearer {token}").parse() {
        req.headers_mut().insert("Authorization", v);
    }
    if let Ok(v) = USER_AGENT.parse() {
        req.headers_mut().insert("User-Agent", v);
    }
    let ws = match tokio::time::timeout(OPEN_TIMEOUT, tokio_tungstenite::connect_async(req)).await {
        Err(_) => {
            log::info!("live link down: timed out opening");
            return (Ended::Retry, false);
        }
        Ok(Err(tungstenite::Error::Http(resp))) => {
            let status = resp.status().as_u16();
            log::info!("live link refused: HTTP {status}");
            if status == 403 || status == 401 {
                // revoked while away? the config endpoint says 401 for an unknown/revoked token
                if let Err(e) = remote.device_config().await {
                    if e.is_unauthorized() {
                        return (revoked(tx), false);
                    }
                }
            }
            return (Ended::Retry, false);
        }
        Ok(Err(e)) => {
            log::info!("live link down: {e}");
            return (Ended::Retry, false);
        }
        Ok(Ok((ws, _))) => ws,
    };
    log::info!("live link connected");
    let (mut write, mut read) = ws.split();
    let mut last_ping = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = write.close().await;
            return (Ended::Finish, true);
        }
        match tokio::time::timeout(TICK, read.next()).await {
            Err(_) => {} // tick
            Ok(None) => {
                log::info!("live link closed");
                return (Ended::Retry, true);
            }
            Ok(Some(Err(e))) => {
                log::info!("live link closed: {e}");
                return (Ended::Retry, true);
            }
            Ok(Some(Ok(msg))) => match msg {
                Message::Text(text) => {
                    match serde_json::from_str::<Value>(text.as_str()) {
                        Ok(v) => {
                            if tx.send(v).is_err() {
                                let _ = write.close().await;
                                return (Ended::Finish, true); // nobody listening
                            }
                        }
                        Err(e) => log::warn!("live message failed: {e}"),
                    }
                }
                Message::Close(frame) => {
                    let code = frame.as_ref().map(|f| u16::from(f.code));
                    if code == Some(4001) {
                        log::info!("live link: this PC was removed from the family");
                        return (revoked(tx), true);
                    }
                    log::info!("live link closed: code {code:?}");
                    return (Ended::Retry, true);
                }
                _ => {}
            },
        }
        if last_ping.elapsed() > PING_EVERY {
            if let Err(e) = write.send(Message::Text("ping".into())).await {
                log::info!("live link closed: {e}");
                return (Ended::Retry, true);
            }
            last_ping = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff() {
        let mut d = FIRST_DELAY;
        let mut seen = vec![];
        for _ in 0..8 {
            seen.push(d);
            d = next_delay(d);
        }
        assert_eq!(seen, vec![2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 120.0, 120.0]);
    }

    #[test]
    fn start_returns_at_once_and_stops() {
        // unpaired remote: the thread waits and retries; starting must not block
        let r = Arc::new(Remote::new("http://127.0.0.1:9", None));
        let t = Instant::now();
        let link = start(r);
        assert!(t.elapsed() < Duration::from_millis(500));
        link.stop();
        assert!(link.messages.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
