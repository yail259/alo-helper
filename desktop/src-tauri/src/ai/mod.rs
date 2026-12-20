//! ai area: help sessions (the agent loop), safety rules, actions, screen capture, scam watch,
//! family alerts, offline help and the weekly summary. Spec: desktop/spec/ai.md.
//!
//! Depends only on `crate::config::Config` (through `to_json()`), `crate::logbook::Logbook`,
//! `crate::remote::Remote` (server URL + token, see `settings::WorkerAuth`), `crate::words` and
//! `crate::paths`. Speaking goes through `SessionUi::speak`.
//!
//! Threads: `HelpSession::run`, `weekly_summary`, `offline::*`, `scam_cover::close_scam_page` and the
//! `*_blocking` helpers block; call them from worker threads. HTTP runs on the area's own tokio
//! runtime (`client::runtime()`), so these are safe to call from any thread, even inside another
//! runtime.
pub mod actions;
pub mod alerts;
pub mod cancel;
pub mod client;
pub mod offline;
pub mod prompts;
pub mod safety;
pub mod scam_cover;
pub mod scanner;
pub mod screen;
pub mod sentences;
pub mod session;
pub mod settings;
pub mod summary;
pub mod winutil;

pub use session::HelpSession;
pub use summary::weekly_summary;

/// A ring with a label, in physical screen pixels.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    pub label: String,
}

/// What the session needs from the controller. All calls come from the session's worker thread.
pub trait SessionUi: Send + Sync {
    fn status(&self, text: &str);
    fn answer_so_far(&self, text: &str);
    fn notice(&self, text: &str);
    fn show_pointers(&self, points: Vec<Pointer>);
    fn clear_pointers(&self);
    /// Blocks up to 100 s. The session calls it on a helper thread and stops waiting the moment the
    /// session is cancelled, so the controller should also close the confirm card on Stop.
    fn confirm(&self, description: &str, allow_voice: bool) -> bool;
    fn acting(&self, at: Option<(i32, i32)>);
    fn done_acting(&self);
    fn move_alo(&self, where_: &str);
    fn speak(&self, text: &str);
    fn speaker_idle(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionOutcome {
    Answer(String),
    /// Final user-facing text (words filled in); the family was already notified where the spec says.
    Error(String),
    /// The server couldn't be reached: run `offline::diagnose` and say `offline_<problem>`.
    Offline,
    Cancelled,
}
