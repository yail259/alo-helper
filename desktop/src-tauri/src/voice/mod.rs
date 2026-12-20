//! voice area: Speaker (Kokoro TTS), Listener (SenseVoice), wake word, stop / talk-over, voice setup.
pub mod listener;
pub mod models;
pub mod setup;
pub mod speaker;
pub mod text;
pub mod wake;

pub use crate::audio::EchoCanceller;
pub use listener::{ListenOpts, Listener};
pub use speaker::Speaker;
pub use text::{echo_of, find_wake, interpret_yes_no, is_question, is_stop, set_aliases};
pub use wake::{StopWatcher, WakeWatcher};
