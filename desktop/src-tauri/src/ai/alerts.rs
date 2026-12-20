//! Family notifications and the other small worker calls this area makes (alert, activity, decide).
//! Same request shape as Python `Remote._call`: JSON body, `User-Agent: Alo/1.0 (Windows helper)`
//! (Cloudflare rejects default UAs), `Authorization: Bearer <device token>`.
use super::client::{USER_AGENT, block, runtime};
use super::screen::Shot;
use super::settings::WorkerAuth;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::Duration;

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .user_agent(USER_AGENT)
        .build()
        .expect("http client")
});

pub(crate) async fn post_json(auth: &WorkerAuth, path: &str, body: Value, timeout: Duration) -> Result<Value> {
    let resp = HTTP
        .post(format!("{}{}", auth.server_url, path))
        .header("Content-Type", "application/json")
        .bearer_auth(auth.token())
        .timeout(timeout)
        .body(serde_json::to_vec(&body)?)
        .send()
        .await
        .map_err(|e| anyhow!("{path}: {}", e.without_url()))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!("{path}: HTTP {} {}", status.as_u16(), text.chars().take(200).collect::<String>()));
    }
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    Ok(serde_json::from_str(&text)?)
}

/// `POST /api/device/alert`; true if the server says it was sent. Failures are logged, never raised.
pub async fn send_alert(auth: Option<&WorkerAuth>, title: &str, message: &str, urgent: bool, kind: &str) -> bool {
    let Some(auth) = auth else { return false };
    let body = json!({"title": title, "message": message, "urgent": urgent, "kind": kind});
    match post_json(auth, "/api/device/alert", body, Duration::from_secs(20)).await {
        Ok(v) => match v.get("sent") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Null) | None => false,
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
            Some(_) => true,
        },
        Err(e) => {
            log::warn!("alert failed: {e}");
            false
        }
    }
}

/// Notify the family (Python `alerts.notify`): true if it reached them. `cfg` is accepted for the
/// contract; the server and token come from the paired Remote.
pub async fn notify(_cfg: &crate::config::Config, title: &str, message: &str, urgent: bool, kind: &str) -> bool {
    let auth = WorkerAuth::current();
    send_alert(auth.as_ref(), title, message, urgent, kind).await
}

/// Fire-and-forget, non-urgent.
pub fn notify_bg(_cfg: &crate::config::Config, title: &str, message: &str, kind: &str) {
    let auth = WorkerAuth::current();
    let (title, message, kind) = (title.to_owned(), message.to_owned(), kind.to_owned());
    runtime().spawn(async move {
        send_alert(auth.as_ref(), &title, &message, false, &kind).await;
    });
}

/// Blocking notify for this area's worker threads.
pub fn notify_blocking(auth: Option<&WorkerAuth>, title: &str, message: &str, urgent: bool, kind: &str) -> bool {
    let auth = auth.cloned();
    let (title, message, kind) = (title.to_owned(), message.to_owned(), kind.to_owned());
    block(async move { send_alert(auth.as_ref(), &title, &message, urgent, &kind).await })
}

/// `POST /api/device/activity` (Q/A for the family feed); failures swallowed.
pub fn activity_blocking(auth: &WorkerAuth, question: &str, answer: &str) {
    let auth = auth.clone();
    let body = json!({"question": question, "answer": answer});
    block(async move {
        if let Err(e) = post_json(&auth, "/api/device/activity", body, Duration::from_secs(20)).await {
            log::info!("activity not sent: {e}");
        }
    });
}

/// `POST /api/device/decide`: the decision model's chance of "yes" for a screenshot (15 s timeout).
pub fn decide_blocking(auth: &WorkerAuth, shot: &Shot, question: &str) -> Result<f64> {
    let auth = auth.clone();
    let body = json!({"image": shot.data_url(), "question": question});
    block(async move {
        let v = post_json(&auth, "/api/device/decide", body, Duration::from_secs(15)).await?;
        match v.get("yes") {
            Some(Value::Number(n)) => n.as_f64().ok_or_else(|| anyhow!("bad yes")),
            Some(Value::String(s)) => Ok(s.trim().parse::<f64>()?),
            _ => Err(anyhow!("decide: no 'yes' in the reply")),
        }
    })
}

#[cfg(test)]
mod live {
    /// The scam watch's decision model through the real server (zero data retention requested):
    /// `cargo test --lib --release -- --ignored try_decide --nocapture` on a paired PC.
    #[test]
    #[ignore]
    fn try_decide() {
        let token = crate::remote::load_token().expect("a paired PC");
        let auth = super::WorkerAuth::new(crate::remote::Remote::server_url(), token);
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(1920, 1080, image::Rgb([250, 250, 250])));
        let shot = crate::ai::screen::from_image(&img, 0, 0, crate::ai::screen::SCAN_EDGE, crate::ai::screen::SCAN_TOKENS).unwrap();
        let p = super::decide_blocking(&auth, &shot, "Is there a scam or fraud attempt on this screen?");
        println!("decision model: {p:?}");
        assert!(p.is_ok());
    }
}
